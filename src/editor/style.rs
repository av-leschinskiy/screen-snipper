//! Editor palettes and CSS: brush and border color presets, window accent border.
use gdk4 as gdk;
use gtk4 as gtk;
use std::cell::RefCell;

use crate::utils;

// Window accent border width
const WINDOW_BORDER_WIDTH: i32 = 3;
// Palette button size
pub(super) const COLOR_POPOVER_BTN_SIZE: i32 = 32;
// Color palette (name for the CSS class and tooltip, RGBA)
pub(super) const COLOR_PALETTE: &[(&str, [f32; 4])] = &[
    ("Red", [1.0, 0.2, 0.2, 1.0]),
    ("Green", [0.2, 0.8, 0.2, 1.0]),
    ("Yellow", [1.0, 0.85, 0.0, 1.0]),
    ("Blue", [0.3, 0.5, 1.0, 1.0]),
    ("Pink", [1.0, 0.4, 1.0, 1.0]),
];

// Window border palette (8 columns × 5 rows = 40 presets), row-major
const BORDER_PALETTE: &[(u8, u8, u8)] = &[
    (0xff, 0x8a, 0x80),
    (0xff, 0xcc, 0x80),
    (0xff, 0xf1, 0x76),
    (0xc5, 0xe1, 0xa5),
    (0x80, 0xcb, 0xc4),
    (0x90, 0xca, 0xf9),
    (0xce, 0x93, 0xd8),
    (0xf8, 0xbb, 0xd0),
    (0xff, 0x52, 0x52),
    (0xff, 0xa7, 0x26),
    (0xff, 0xe1, 0x4d),
    (0x66, 0xbb, 0x6a),
    (0x26, 0xa6, 0x9a),
    (0x42, 0xa5, 0xf5),
    (0xab, 0x47, 0xbc),
    (0xf0, 0x62, 0x92),
    (0xe0, 0x1b, 0x24),
    (0xe8, 0x59, 0x0c),
    (0xf5, 0xc2, 0x11),
    (0x2e, 0x9e, 0x44),
    (0x1a, 0x9b, 0x8a),
    (0x35, 0x84, 0xe4),
    (0x91, 0x41, 0xac),
    (0xe8, 0x43, 0x93),
    (0xb7, 0x1c, 0x1c),
    (0xbf, 0x36, 0x0c),
    (0xc7, 0x91, 0x00),
    (0x1b, 0x5e, 0x20),
    (0x00, 0x69, 0x5c),
    (0x15, 0x65, 0xc0),
    (0x6a, 0x1b, 0x9a),
    (0xad, 0x14, 0x57),
    (0xff, 0xff, 0xff),
    (0xde, 0xdd, 0xda),
    (0xc0, 0xbf, 0xbc),
    (0x9a, 0x99, 0x96),
    (0x77, 0x76, 0x7b),
    (0x5e, 0x5c, 0x64),
    (0x3d, 0x38, 0x46),
    (0x00, 0x00, 0x00),
];

/// gdk::RGBA from a config array.
pub(super) fn rgba_from_arr(c: [f32; 4]) -> gdk::RGBA {
    gdk::RGBA::new(c[0], c[1], c[2], c[3])
}

/// Converts gdk::RGBA into a config array.
pub(super) fn rgba_to_arr(c: &gdk::RGBA) -> [f32; 4] {
    [c.red(), c.green(), c.blue(), c.alpha()]
}

/// CSS rule of the window accent border for the given color.
fn window_border_css(color: &gdk::RGBA) -> String {
    format!(
        "window.screen-snipper-bordered {{ border: {}px solid {}; }}",
        WINDOW_BORDER_WIDTH,
        rgba_css(color),
    )
}

/// Applies the chosen border color: repaints the windows, saves the config.
pub(super) fn apply_border_color(color: gdk::RGBA, border_css: &gtk::CssProvider) {
    border_css.load_from_string(&window_border_css(&color));
    persist_config(|c| c.border_color = rgba_to_arr(&color));
}

/// Changes one setting in the config. Writing a whole in-memory copy is not an option:
/// one process has several editors open, and one copy would overwrite
/// another editor's changes.
pub(super) fn persist_config(update: impl FnOnce(&mut utils::Config)) {
    let mut config = utils::load_config();
    update(&mut config);
    if let Err(e) = utils::save_config(&config) {
        eprintln!("Failed to save config: {e}");
    }
}

thread_local! {
    // Border color provider shared by every window of the process
    static BORDER_CSS: RefCell<Option<gtk::CssProvider>> = const { RefCell::new(None) };
}

/// Registers (once per process) the CSS of the palette presets and window border;
/// returns the border provider for repainting.
pub(super) fn shared_css(border_color: &gdk::RGBA) -> gtk::CssProvider {
    if let Some(provider) = BORDER_CSS.with_borrow(|p| p.clone()) {
        return provider;
    }
    let display = gdk::Display::default().expect("cannot get default display");
    let add = |provider: &gtk::CssProvider| {
        gtk::style_context_add_provider_for_display(
            &display,
            provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    };

    let mut palette = String::new();
    for (name, c) in COLOR_PALETTE {
        let rgba = rgba_from_arr(*c);
        palette += &color_button_css(
            &format!("button.screen-snipper-color-{name}"),
            &rgba,
            COLOR_POPOVER_BTN_SIZE,
        );
    }
    for (i, rgba) in border_palette().enumerate() {
        palette += &color_button_css(
            &format!("button.screen-snipper-border-{i}"),
            &rgba,
            COLOR_POPOVER_BTN_SIZE,
        );
    }
    let palette_css = gtk::CssProvider::new();
    palette_css.load_from_string(&palette);
    add(&palette_css);

    let border_css = gtk::CssProvider::new();
    border_css.load_from_string(&window_border_css(border_color));
    add(&border_css);
    BORDER_CSS.set(Some(border_css.clone()));
    border_css
}

pub(super) fn border_palette() -> impl Iterator<Item = gdk::RGBA> {
    BORDER_PALETTE.iter().map(|(r, g, b)| {
        gdk::RGBA::new(*r as f32 / 255.0, *g as f32 / 255.0, *b as f32 / 255.0, 1.0)
    })
}

/// Color as #rrggbb — the name of a border preset.
pub(super) fn rgba_hex(c: &gdk::RGBA) -> String {
    let byte = |v: f32| (v * 255.0).round() as u8;
    format!(
        "#{:02x}{:02x}{:02x}",
        byte(c.red()),
        byte(c.green()),
        byte(c.blue())
    )
}

/// Builds an rgba(r,g,b,a) CSS fragment from gdk::RGBA.
fn rgba_css(c: &gdk::RGBA) -> String {
    format!(
        "rgba({},{},{},{})",
        (c.red() * 255.0) as u8,
        (c.green() * 255.0) as u8,
        (c.blue() * 255.0) as u8,
        c.alpha(),
    )
}

fn color_button_css(class: &str, rgba: &gdk::RGBA, size: i32) -> String {
    format!(
        "{} {{ background: {}; border-radius: 4px; min-width: {}px; min-height: {}px; padding: 0; }}",
        class,
        rgba_css(rgba),
        size, size,
    )
}
