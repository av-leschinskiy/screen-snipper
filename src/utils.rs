//! Screenshot paths and names, atomic file writes, config, shared geometry.
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

/// App name: screenshots folder, config directory, file prefix.
pub const APP_NAME: &str = "screen-snipper";
/// App id: D-Bus name of the single instance, desktop file and icon (data/).
pub const APP_ID: &str = "dev.screensnipper.app";

/// Screenshots directory: XDG_PICTURES_DIR/Screenshots/APP_NAME/
pub fn screenshots_dir() -> PathBuf {
    let pictures = dirs::picture_dir().unwrap_or_else(|| {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("/tmp"))
            .join("Pictures")
    });
    pictures.join("Screenshots").join(APP_NAME)
}

/// Background around the image in the editor and on the board (dark grey).
pub const CANVAS_BG: (f64, f64, f64) = (0.12, 0.12, 0.12);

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

/// path, or, if it is taken, path with a -2, -3, … suffix before the extension.
fn free_path(path: &Path) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = path.extension().unwrap_or_default().to_string_lossy();
    (1..)
        .map(|n| match n {
            1 => path.to_path_buf(),
            n => path.with_file_name(format!("{stem}-{n}.{ext}")),
        })
        .find(|p| !p.exists())
        .expect("endless name search")
}

/// Atomic write: into a temporary file next to path, then rename over it.
/// On any error the previous file stays untouched.
fn write_atomic(
    path: &Path,
    write: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>,
) -> std::io::Result<()> {
    // Write to the symlink target: rename would replace the link itself
    let path = match std::fs::canonicalize(path) {
        Ok(target) => target,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => path.to_path_buf(),
        Err(e) => return Err(e),
    };
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    // Free name: never touch a temporary file left by a crashed process
    let tmp = free_path(&path.with_file_name(format!(".{name}.tmp")));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)?;
    let result = (|| {
        // Replacing must not change the permissions of an existing file
        if let Ok(meta) = std::fs::metadata(&path) {
            file.set_permissions(meta.permissions())?;
        }
        write(&mut file)?;
        file.sync_all()?;
        std::fs::rename(&tmp, &path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

pub fn save_png(surface: &cairo::ImageSurface, path: &Path) -> std::io::Result<()> {
    write_atomic(path, |file| {
        surface
            .write_to_png(file)
            .map_err(|e| std::io::Error::other(e.to_string()))
    })
}

/// Copies a file atomically: an interrupted copy leaves no half-written file.
pub fn copy_file(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut source = std::fs::File::open(from)?;
    write_atomic(to, |file| std::io::copy(&mut source, file).map(drop))
}

/// "Fit" scale (never above 1:1) and offset that centers the content in the area.
pub fn fit_transform(content_w: f64, content_h: f64, view_w: f64, view_h: f64) -> (f64, f64, f64) {
    let scale = (view_w / content_w).min(view_h / content_h).min(1.0);
    (
        scale,
        (view_w - content_w * scale) / 2.0,
        (view_h - content_h * scale) / 2.0,
    )
}

/// Share of the screen a new window may take at most. GNOME maximizes a new window
/// that covers about 80% of the work area (`org.gnome.mutter auto-maximize`), so the
/// editor stays well below that and opens at the same size on every monitor.
pub const MAX_INITIAL_SCREEN_SHARE: f64 = 0.6;

/// Initial window size for content of `content` size plus `chrome_h` of panels:
/// the content at actual size, capped by `MAX_INITIAL_SCREEN_SHARE` of `screen`.
pub fn initial_window_size(
    content: (i32, i32),
    chrome_h: i32,
    screen: Option<(i32, i32)>,
) -> (i32, i32) {
    let (w, h) = (content.0, content.1 + chrome_h);
    match screen {
        Some((screen_w, screen_h)) => {
            let cap = |side: i32| (f64::from(side) * MAX_INITIAL_SCREEN_SHARE) as i32;
            (w.min(cap(screen_w)), h.min(cap(screen_h)))
        }
        None => (w, h),
    }
}

/// Zoom steps of the editor: round percentages, as in image viewers.
pub const ZOOM_STEPS: &[f64] = &[0.25, 0.33, 0.5, 0.67, 1.0, 1.5, 2.0, 3.0, 4.0];

/// The zoom step after `current` in the given direction; the last step stays.
pub fn next_zoom(current: f64, zoom_in: bool) -> f64 {
    // A step this close to the current zoom is the current one, not the next
    const SAME: f64 = 0.01;
    if zoom_in {
        ZOOM_STEPS
            .iter()
            .copied()
            .find(|&z| z > current + SAME)
            .unwrap_or(ZOOM_STEPS[ZOOM_STEPS.len() - 1])
    } else {
        ZOOM_STEPS
            .iter()
            .rev()
            .copied()
            .find(|&z| z < current - SAME)
            .unwrap_or(ZOOM_STEPS[0])
    }
}

/// Zoom at which an area (image pixels) fills the page, within the zoom steps.
pub fn zoom_for_area(area_w: f64, area_h: f64, page_w: f64, page_h: f64) -> f64 {
    (page_w / area_w)
        .min(page_h / area_h)
        .clamp(ZOOM_STEPS[0], ZOOM_STEPS[ZOOM_STEPS.len() - 1])
}

/// Canvas length along one axis at a zoom: the zoomed content in whole pixels (the
/// canvas asks for that), at least the visible page.
pub fn zoom_canvas(content: f64, zoom: f64, page: f64) -> f64 {
    page.max((content * zoom).ceil())
}

/// Scale and offset at a set zoom on a page of the given size: the content is
/// centered on its canvas (`zoom_canvas`), which scrolls once larger than the page.
pub fn zoom_transform(
    content_w: f64,
    content_h: f64,
    zoom: f64,
    page_w: f64,
    page_h: f64,
) -> (f64, f64, f64) {
    let offset =
        |content: f64, page: f64| (zoom_canvas(content, zoom, page) - content * zoom) / 2.0;
    (zoom, offset(content_w, page_w), offset(content_h, page_h))
}

/// Scroll along one axis that keeps a content point where it is on screen after
/// a zoom change: (canvas size, scroll value). `position` — the point in content
/// coordinates, `on_page` — where it is within the visible page.
pub fn scroll_for_anchor(
    position: f64,
    zoom: f64,
    content: f64,
    page: f64,
    on_page: f64,
) -> (f64, f64) {
    let canvas = zoom_canvas(content, zoom, page);
    let offset = (canvas - content * zoom) / 2.0;
    let value = (offset + position * zoom - on_page).clamp(0.0, canvas - page);
    (canvas, value)
}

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

pub fn load_config() -> Config {
    let path = config_path();
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<Config>(&s).ok())
        .map(Config::sanitized)
        .unwrap_or_default()
}

pub fn save_config(config: &Config) -> std::io::Result<()> {
    let path = config_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string(config)?;
    write_atomic(&path, |file| file.write_all(json.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn test_fit_transform_shrinks_and_centers() {
        assert_eq!(fit_transform(200.0, 100.0, 100.0, 100.0), (0.5, 0.0, 25.0));
    }

    #[test]
    fn test_initial_window_size_caps_by_screen_share() {
        assert_eq!(
            initial_window_size((2560, 1440), 90, Some((2560, 1440))),
            (1536, 864)
        );
    }

    #[test]
    fn test_initial_window_size_keeps_small_content() {
        assert_eq!(
            initial_window_size((400, 300), 90, Some((2560, 1440))),
            (400, 390)
        );
        assert_eq!(initial_window_size((4000, 3000), 90, None), (4000, 3090));
    }

    #[test]
    fn test_fit_transform_never_upscales() {
        assert_eq!(fit_transform(50.0, 50.0, 100.0, 100.0), (1.0, 25.0, 25.0));
    }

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

    #[test]
    fn test_free_path_adds_suffix_when_taken() {
        let dir = std::env::temp_dir().join(format!("ss-free-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.png");
        assert_eq!(free_path(&path), path);
        std::fs::write(&path, b"x").unwrap();
        assert_eq!(free_path(&path), dir.join("a-2.png"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn test_copy_file_keeps_the_source() {
        let dir = std::env::temp_dir().join(format!("ss-copy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (from, to) = (dir.join("portal.png"), dir.join("ours.png"));
        std::fs::write(&from, b"shot").unwrap();
        copy_file(&from, &to).unwrap();
        assert_eq!(std::fs::read(&from).unwrap(), b"shot");
        assert_eq!(std::fs::read(&to).unwrap(), b"shot");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn test_write_atomic_keeps_original_on_error() {
        let dir = std::env::temp_dir().join(format!("ss-atomic-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.png");
        std::fs::write(&path, b"old").unwrap();
        let err = write_atomic(&path, |f| {
            f.write_all(b"partial")?;
            Err(std::io::Error::other("boom"))
        });
        assert!(err.is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"old");
        // Temporary file is removed
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        write_atomic(&path, |f| f.write_all(b"new")).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        // Through a symlink the target changes, the link stays a link
        let link = dir.join("link.png");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        write_atomic(&link, |f| f.write_all(b"via link")).unwrap();
        assert!(link.is_symlink());
        assert_eq!(std::fs::read(&path).unwrap(), b"via link");
        std::fs::remove_dir_all(&dir).unwrap();
    }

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

    #[test]
    fn test_next_zoom_walks_the_steps() {
        assert_eq!(next_zoom(1.0, true), 1.5);
        assert_eq!(next_zoom(1.0, false), 0.67);
        // From the fit scale — to the nearest step in that direction
        assert_eq!(next_zoom(0.42, true), 0.5);
        assert_eq!(next_zoom(0.42, false), 0.33);
        assert_eq!(next_zoom(0.334, false), 0.25);
        // The ends stay
        assert_eq!(next_zoom(4.0, true), 4.0);
        assert_eq!(next_zoom(0.25, false), 0.25);
    }

    #[test]
    fn test_zoom_transform_centers_content_on_its_canvas() {
        // Smaller than the page — centered on it
        assert_eq!(
            zoom_transform(100.0, 50.0, 2.0, 400.0, 300.0),
            (2.0, 100.0, 100.0)
        );
        // Larger — the canvas is the zoomed content rounded up to whole pixels
        assert_eq!(
            zoom_transform(100.5, 50.0, 4.0, 400.0, 300.0),
            (4.0, 0.0, 50.0)
        );
        assert_eq!(
            zoom_transform(100.1, 50.0, 4.0, 300.0, 300.0).1,
            0.30000000000001137
        );
    }

    #[test]
    fn test_scroll_for_anchor_keeps_the_point_in_place() {
        // Content 1000 at 2x on a 500 page: the point 300 shown at 100 of the page
        let (canvas, value) = scroll_for_anchor(300.0, 2.0, 1000.0, 500.0, 100.0);
        assert_eq!(canvas, 2000.0);
        assert_eq!(600.0 - value, 100.0);
        // Near the start the scroll can't go below zero
        assert_eq!(scroll_for_anchor(10.0, 2.0, 1000.0, 500.0, 250.0).1, 0.0);
        // Smaller than the page — nothing to scroll, the canvas fills the page
        assert_eq!(
            scroll_for_anchor(10.0, 0.5, 600.0, 500.0, 0.0),
            (500.0, 0.0)
        );
    }

    #[test]
    fn test_zoom_for_area_fits_the_area_within_the_steps() {
        // The narrower side of the page decides
        assert_eq!(zoom_for_area(200.0, 100.0, 800.0, 600.0), 4.0);
        assert_eq!(zoom_for_area(400.0, 300.0, 800.0, 450.0), 1.5);
        // A tiny area stops at the largest step, a huge one at the smallest
        assert_eq!(zoom_for_area(5.0, 5.0, 800.0, 600.0), 4.0);
        assert_eq!(zoom_for_area(8000.0, 6000.0, 800.0, 600.0), 0.25);
    }
}
