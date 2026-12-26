//! Capture: a screenshot taken via the XDG Desktop Portal is copied to the screenshots folder and opened in the editor.
use gtk4::gio;
use gtk4::glib;
use std::path::PathBuf;

use crate::editor::{self, EditorOptions};
use crate::{files, paths, Result};

/// Runs the capture flow: GNOME screenshot dialog → copy into our folder → editor.
pub fn start_capture(app: &libadwaita::Application) {
    // Held until the editor window is open, which then holds the app itself.
    // After a failure the app has no windows and exits by itself; quit() would also
    // close other windows (the board)
    let hold_guard = gio::prelude::ApplicationExtManual::hold(app);
    let app = app.clone();
    glib::spawn_future_local(async move {
        if let Err(e) = capture_and_edit(&app).await {
            eprintln!("{e}");
        }
        drop(hold_guard);
    });
}

async fn capture_and_edit(app: &libadwaita::Application) -> Result<()> {
    let path = capture_to_file().await?;
    editor::open_editor(app, path, EditorOptions::captured_image())
}

/// Takes a screenshot and copies it into our folder with our name format. The portal
/// file stays as the untouched original: the editor saves the drawing and crop into our
/// copy, and a botched edit can start over from the original.
async fn capture_to_file() -> Result<PathBuf> {
    let original = take_portal_screenshot()
        .await
        .map_err(|e| format!("Portal screenshot cancelled or failed: {e}"))?;
    let path = paths::new_screenshot_path()
        .map_err(|e| format!("Failed to create screenshot path: {e}"))?;
    files::copy_file(&original, &path).map_err(|e| format!("Failed to copy screenshot: {e}"))?;
    Ok(path)
}

/// The file the portal saved the screenshot to.
async fn take_portal_screenshot() -> Result<PathBuf> {
    use ashpd::desktop::screenshot::Screenshot;

    let response = Screenshot::request()
        .interactive(true)
        .send()
        .await?
        .response()?;
    response
        .uri()
        .to_file_path()
        .map_err(|()| "the portal returned no local file".into())
}
