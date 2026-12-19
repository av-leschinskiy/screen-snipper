//! Images on the clipboard: cairo surfaces to textures and back without PNG encoding,
//! and keeping the process alive while the clipboard holds our copy.
use gdk4 as gdk;
use gtk4::prelude::*;
use gtk4::{gio, glib};
use std::cell::RefCell;

/// Puts the image on the clipboard and keeps the app up while it stays there.
pub fn copy_surface(
    surface: &cairo::ImageSurface,
    clipboard: &gdk::Clipboard,
) -> Result<(), cairo::BorrowError> {
    let texture = surface_to_texture(surface)?;
    clipboard.set_texture(&texture);
    hold_while_clipboard_is_ours(clipboard);
    Ok(())
}

/// Copies surface pixels into a texture without PNG encoding. Cairo ARGB32
/// on little-endian is exactly B8G8R8A8 premultiplied, RGB24 (PNG without alpha) is
/// B8G8R8X8; the reverse conversion is `texture_to_surface`.
fn surface_to_texture(surface: &cairo::ImageSurface) -> Result<gdk::Texture, cairo::BorrowError> {
    let format = match surface.format() {
        cairo::Format::Rgb24 => gdk::MemoryFormat::B8g8r8x8,
        _ => gdk::MemoryFormat::B8g8r8a8Premultiplied,
    };
    let mut texture = None;
    surface.with_data(|data| {
        texture = Some(gdk::MemoryTexture::new(
            surface.width(),
            surface.height(),
            format,
            &glib::Bytes::from(data),
            surface.stride() as usize,
        ));
    })?;
    Ok(texture
        .expect("with_data calls the closure on success")
        .upcast())
}

/// Copies texture pixels into a cairo surface. The default download format is
/// B8G8R8A8 premultiplied, which on little-endian is exactly cairo ARGB32.
pub fn texture_to_surface(texture: &gdk::Texture) -> Result<cairo::ImageSurface, cairo::Error> {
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

thread_local! {
    // The hold of the app while the clipboard holds its copy, and the handler that
    // ends it; one for all copies — they end together when another app copies
    static CLIPBOARD_HOLD: RefCell<Option<(gio::ApplicationHoldGuard, glib::SignalHandlerId)>> =
        const { RefCell::new(None) };
}

/// On Wayland the copied screenshot lives in this process: closing the last window
/// would quit it and empty the clipboard. The app stays up without windows until
/// another app takes the clipboard.
fn hold_while_clipboard_is_ours(clipboard: &gdk::Clipboard) {
    if CLIPBOARD_HOLD.with_borrow(Option::is_some) {
        return;
    }
    let Some(app) = gio::Application::default() else {
        return;
    };
    let handler = clipboard.connect_changed(|clipboard| {
        if clipboard.is_local() {
            return;
        }
        if let Some((_hold, handler)) = CLIPBOARD_HOLD.take() {
            clipboard.disconnect(handler);
        }
    });
    CLIPBOARD_HOLD.set(Some((app.hold(), handler)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_surface_to_texture_preserves_dimensions_and_pixels() {
        let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 17, 23).unwrap();
        let cr = cairo::Context::new(&surface).unwrap();
        cr.set_source_rgba(1.0, 0.0, 0.0, 0.5);
        cr.paint().unwrap();
        // Last row in another color — checks the stride
        cr.set_operator(cairo::Operator::Source);
        cr.set_source_rgb(0.0, 0.0, 1.0);
        cr.rectangle(0.0, 22.0, 17.0, 1.0);
        cr.fill().unwrap();
        drop(cr);

        let texture = surface_to_texture(&surface).unwrap();

        assert_eq!(texture.width(), 17);
        assert_eq!(texture.height(), 23);
        // Default download is B8G8R8A8 premultiplied: semi-transparent red
        let mut pixels = vec![0u8; 17 * 23 * 4];
        texture.download(&mut pixels, 17 * 4);
        assert_eq!(&pixels[0..4], &[0, 0, 128, 128]);
        let last_row = 22 * 17 * 4;
        assert_eq!(&pixels[last_row..last_row + 4], &[255, 0, 0, 255]);
    }

    #[test]
    fn test_surface_to_texture_treats_rgb24_as_opaque() {
        let surface = cairo::ImageSurface::create(cairo::Format::Rgb24, 2, 2).unwrap();
        let texture = surface_to_texture(&surface).unwrap();
        let mut pixels = vec![0u8; 2 * 2 * 4];
        texture.download(&mut pixels, 2 * 4);
        assert_eq!(&pixels[0..4], &[0, 0, 0, 255]);
    }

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

    #[test]
    fn test_surface_survives_the_round_trip() {
        let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 3, 2).unwrap();
        let cr = cairo::Context::new(&surface).unwrap();
        cr.set_source_rgba(0.0, 1.0, 0.0, 0.5);
        cr.paint().unwrap();
        drop(cr);
        let mut back = texture_to_surface(&surface_to_texture(&surface).unwrap()).unwrap();
        assert_eq!((back.width(), back.height()), (3, 2));
        assert_eq!(&back.data().unwrap()[0..4], &surface.data().unwrap()[0..4]);
    }
}
