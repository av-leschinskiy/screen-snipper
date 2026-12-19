//! Collage board: images are pasted from the clipboard (Ctrl+V) and arranged with the mouse;
//! "Combine" merges them into one screenshot and opens it in the editor.
mod canvas;
mod model;
mod render;

use gdk4 as gdk;
use gtk4 as gtk;
use gtk4::prelude::*;
use gtk4::{gio, glib};
use libadwaita::prelude::*;
use std::cell::RefCell;
use std::rc::{Rc, Weak};

use crate::editor::{self, EditorOptions};
use crate::{files, paths};
use canvas::Canvas;

const DEFAULT_WIDTH: i32 = 1400;
const DEFAULT_HEIGHT: i32 = 900;

thread_local! {
    // The open board of the process; its window handlers own the canvas
    static OPEN: RefCell<Option<(glib::WeakRef<libadwaita::ApplicationWindow>, Weak<Canvas>)>> =
        const { RefCell::new(None) };
}

/// Shortcuts for the board actions (`win.*` of its window).
pub fn register_accels(app: &libadwaita::Application) {
    app.set_accels_for_action("win.paste", &["<Control>v"]);
    app.set_accels_for_action("win.delete", &["Delete"]);
}

/// Puts an image on the board, opening it if needed.
pub fn add_to_board(app: &libadwaita::Application, surface: cairo::ImageSurface) {
    open_board(app).add_fragment(surface);
}

/// Raises the open board or opens a new one; returns its canvas.
pub fn open_board(app: &libadwaita::Application) -> Rc<Canvas> {
    let open = OPEN.with_borrow(|o| {
        o.as_ref()
            .and_then(|(w, c)| Some((w.upgrade()?, c.upgrade()?)))
    });
    if let Some((window, canvas)) = open {
        window.present();
        return canvas;
    }
    build_window(app)
}

fn build_window(app: &libadwaita::Application) -> Rc<Canvas> {
    let window = libadwaita::ApplicationWindow::builder()
        .application(app)
        .title("Board")
        .default_width(DEFAULT_WIDTH)
        .default_height(DEFAULT_HEIGHT)
        .icon_name(crate::APP_ID)
        .build();

    let toasts = libadwaita::ToastOverlay::new();
    let canvas = Canvas::new();

    let combine_btn = gtk::Button::builder()
        .label("Combine")
        .tooltip_text("Merge into one screenshot and open it in the editor")
        .css_classes(["suggested-action"])
        .build();
    {
        let (app, canvas, window, toasts) = (
            app.downgrade(),
            Rc::downgrade(&canvas),
            window.downgrade(),
            toasts.downgrade(),
        );
        combine_btn.connect_clicked(move |_| {
            if let (Some(app), Some(canvas), Some(window), Some(toasts)) = (
                app.upgrade(),
                canvas.upgrade(),
                window.upgrade(),
                toasts.upgrade(),
            ) {
                combine(&app, &canvas, &window, &toasts);
            }
        });
    }

    // === Actions: paste (Ctrl+V), remove the selected piece (Delete) ===
    let paste_action = gio::SimpleAction::new("paste", None);
    {
        let (canvas, window, toasts) = (canvas.clone(), window.downgrade(), toasts.downgrade());
        paste_action.connect_activate(move |_, _| {
            if let (Some(window), Some(toasts)) = (window.upgrade(), toasts.upgrade()) {
                paste(&canvas, &window.clipboard(), toasts);
            }
        });
    }
    window.add_action(&paste_action);
    let delete_action = gio::SimpleAction::new("delete", None);
    {
        let canvas = canvas.clone();
        delete_action.connect_activate(move |_, _| canvas.remove_selected());
    }
    window.add_action(&delete_action);

    // A non-empty board asks before closing
    {
        let canvas = canvas.clone();
        window.connect_close_request(move |win| {
            if canvas.is_empty() {
                return glib::Propagation::Proceed;
            }
            let dialog = libadwaita::AlertDialog::new(
                Some("Discard Board?"),
                Some("Pasted images will be lost."),
            );
            dialog.add_responses(&[("cancel", "Cancel"), ("discard", "Discard")]);
            dialog.set_response_appearance("discard", libadwaita::ResponseAppearance::Destructive);
            dialog.set_default_response(Some("cancel"));
            dialog.set_close_response("cancel");
            let (canvas, win_ref) = (canvas.clone(), win.clone());
            dialog.choose(win, gio::Cancellable::NONE, move |response| {
                if response == "discard" {
                    canvas.clear();
                    win_ref.close();
                }
            });
            glib::Propagation::Stop
        });
    }

    let header = libadwaita::HeaderBar::new();
    header.pack_end(&combine_btn);
    let toolbar_view = libadwaita::ToolbarView::new();
    toolbar_view.add_top_bar(&header);
    toolbar_view.set_content(Some(&canvas.widget));
    toasts.set_child(Some(&toolbar_view));
    window.set_content(Some(&toasts));
    window.present();
    OPEN.set(Some((window.downgrade(), Rc::downgrade(&canvas))));
    canvas
}

/// Reads an image from the clipboard and puts it on the board.
fn paste(canvas: &Rc<Canvas>, clipboard: &gdk::Clipboard, toasts: libadwaita::ToastOverlay) {
    let (canvas, clipboard) = (canvas.clone(), clipboard.clone());
    glib::spawn_future_local(async move {
        let surface = match clipboard.read_texture_future().await {
            Ok(Some(texture)) => texture_to_surface(&texture).map_err(|e| e.to_string()),
            Ok(None) => Err("no image in the clipboard".to_string()),
            Err(e) => Err(e.to_string()),
        };
        match surface {
            Ok(surface) => canvas.add_fragment(surface),
            Err(e) => toasts.add_toast(libadwaita::Toast::new(&format!("Couldn't paste: {e}"))),
        }
    });
}

/// Copies texture pixels into a cairo surface. The default download format is
/// B8G8R8A8 premultiplied, which on little-endian is exactly cairo ARGB32.
fn texture_to_surface(texture: &gdk::Texture) -> Result<cairo::ImageSurface, cairo::Error> {
    let mut surface =
        cairo::ImageSurface::create(cairo::Format::ARgb32, texture.width(), texture.height())?;
    let stride = surface.stride() as usize;
    {
        let mut data = surface.data().map_err(|_| cairo::Error::SurfaceFinished)?;
        texture.download(&mut data, stride);
    }
    surface.mark_dirty();
    Ok(surface)
}

/// "Combine": new screenshot → editor (with auto-copy) → the board closes.
fn combine(
    app: &libadwaita::Application,
    canvas: &Canvas,
    window: &libadwaita::ApplicationWindow,
    toasts: &libadwaita::ToastOverlay,
) {
    if canvas.is_empty() {
        toasts.add_toast(libadwaita::Toast::new(
            "The board is empty — paste a screenshot (Ctrl+V)",
        ));
        return;
    }
    let saved = canvas
        .render()
        .map_err(|e| e.to_string())
        .and_then(|surface| {
            let path = paths::new_screenshot_path().map_err(|e| e.to_string())?;
            files::save_png(&surface, &path).map_err(|e| e.to_string())?;
            Ok(path)
        });
    match saved {
        Ok(path) => {
            if let Err(e) = editor::open_editor(app, path, EditorOptions::captured_image()) {
                toasts.add_toast(libadwaita::Toast::new(&e));
                return;
            }
            // An empty board closes without asking
            canvas.clear();
            window.close();
        }
        Err(e) => toasts.add_toast(libadwaita::Toast::new(&format!(
            "Couldn't save the collage: {e}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_texture_to_surface_keeps_size_and_pixels() {
        // 2×1: red and semi-transparent blue, RGBA straight alpha
        let bytes = glib::Bytes::from_owned(vec![255u8, 0, 0, 255, 0, 0, 255, 128]);
        let texture = gdk::MemoryTexture::new(2, 1, gdk::MemoryFormat::R8g8b8a8, &bytes, 8);
        let mut surface = texture_to_surface(texture.upcast_ref()).unwrap();
        assert_eq!((surface.width(), surface.height()), (2, 1));
        let data = surface.data().unwrap();
        // ARGB32 little-endian: [B, G, R, A], premultiplied
        assert_eq!(&data[0..4], &[0, 0, 255, 255]);
        assert_eq!(&data[4..8], &[128, 0, 0, 128]);
    }
}
