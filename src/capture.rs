//! Capture: a screenshot taken via the XDG Desktop Portal is copied to the screenshots folder and opened in the editor.
use ashpd::desktop::screenshot::Screenshot;
use gtk4::gio;
use gtk4::glib;
use std::path::{Path, PathBuf};

use crate::editor::{self, EditorOptions};
use crate::report::report;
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
            report("Couldn't take a screenshot", &e);
        }
        drop(hold_guard);
    });
}

async fn capture_and_edit(app: &libadwaita::Application) -> Result<()> {
    let Some(original) = take_portal_screenshot().await? else {
        return Ok(());
    };
    // The portal file stays as the untouched original: the editor saves the drawing and
    // crop into our copy, and a botched edit can start over from the original
    let path = copy_to_our_folder(&original).map_err(|e| format!("couldn't save it: {e}"))?;
    editor::open_editor(app, path, EditorOptions::captured_image())
}

fn copy_to_our_folder(original: &Path) -> std::io::Result<PathBuf> {
    let path = paths::new_screenshot_path()?;
    files::copy_file(original, &path)?;
    Ok(path)
}

/// The file the portal saved the screenshot to; None if the user closed the overlay.
async fn take_portal_screenshot() -> Result<Option<PathBuf>> {
    let request = Screenshot::request().interactive(true).send().await;
    let screenshot = match request.and_then(|request| request.response()) {
        Ok(screenshot) => screenshot,
        // GNOME answers Other, not Cancelled, when the overlay is closed. It answers the
        // same when it could not save the file; only its own journal tells the two apart
        Err(ashpd::Error::Response(_)) => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let path = screenshot
        .uri()
        .to_file_path()
        .map_err(|()| "the portal returned no local file")?;
    Ok(Some(path))
}
