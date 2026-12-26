//! Capture: a screenshot taken via the XDG Desktop Portal is copied to the screenshots folder and opened in the editor.
use gtk4::gio::{self, prelude::FileExt};
use gtk4::glib;
use std::path::PathBuf;

use crate::{files, paths, Result};

/// Runs the capture flow: GNOME screenshot dialog → copy into our folder → on_done(path).
pub fn start_capture(app: &libadwaita::Application, on_done: impl Fn(PathBuf) + 'static) {
    // Held until on_done has opened the editor window, which then holds the app itself.
    // After a failure the app has no windows and exits by itself; quit() would also
    // close other windows (the board)
    let hold_guard = gio::prelude::ApplicationExtManual::hold(app);
    glib::spawn_future_local(async move {
        match capture_to_file().await {
            Ok(path) => on_done(path),
            Err(e) => eprintln!("{e}"),
        }
        drop(hold_guard);
    });
}

/// Takes a screenshot and copies it into our folder with our name format. The portal
/// file stays as the untouched original: the editor saves the drawing and crop into our
/// copy, and a botched edit can start over from the original.
async fn capture_to_file() -> Result<PathBuf> {
    let uri = take_portal_screenshot()
        .await
        .map_err(|e| format!("Portal screenshot cancelled or failed: {e}"))?;
    let path = paths::new_screenshot_path()
        .map_err(|e| format!("Failed to create screenshot path: {e}"))?;
    files::copy_file(&uri_to_path(&uri), &path)
        .map_err(|e| format!("Failed to copy screenshot: {e}"))?;
    Ok(path)
}

async fn take_portal_screenshot() -> std::result::Result<String, ashpd::Error> {
    use ashpd::desktop::screenshot::Screenshot;

    let response = Screenshot::request()
        .interactive(true)
        .send()
        .await?
        .response()?;
    Ok(response.uri().to_string())
}

/// The file behind a `file://` URI; anything else is taken as a path already.
fn uri_to_path(uri: &str) -> PathBuf {
    gio::File::for_uri(uri)
        .path()
        .unwrap_or_else(|| PathBuf::from(uri))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_uri_to_path_decodes_a_file_uri() {
        assert_eq!(
            uri_to_path("file:///home/me/Pictures/Screenshot%20from%202026.png"),
            PathBuf::from("/home/me/Pictures/Screenshot from 2026.png")
        );
        assert_eq!(
            uri_to_path("file:///tmp/%D1%81%D0%BD%D0%B8%D0%BC%D0%BE%D0%BA.png"),
            PathBuf::from("/tmp/снимок.png")
        );
    }

    #[test]
    fn test_uri_to_path_keeps_what_is_not_a_file_uri() {
        assert_eq!(uri_to_path("/tmp/shot.png"), PathBuf::from("/tmp/shot.png"));
        assert_eq!(
            uri_to_path("https://example.com/shot.png"),
            PathBuf::from("https://example.com/shot.png")
        );
    }
}
