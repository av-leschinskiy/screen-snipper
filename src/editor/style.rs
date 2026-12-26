//! Editor palettes and CSS: brush and border color presets, window accent border.
use gtk4 as gtk;
use gtk4::gdk;
use std::cell::RefCell;

use crate::color::Color;
use crate::config::Config;
use crate::report::report;

// Window accent border width
pub(super) const WINDOW_BORDER_WIDTH: i32 = 3;
// A swatch brighter than this gets a black check mark, a darker one a white
const LIGHT_SWATCH: f32 = 0.6;
// Palette button size
pub(super) const COLOR_POPOVER_BTN_SIZE: i32 = 32;
// Color palette (name for the CSS class and tooltip, color)
pub(super) const COLOR_PALETTE: &[(&str, Color)] = &[
    ("Red", Color::new(1.0, 0.2, 0.2, 1.0)),
    ("Green", Color::new(0.2, 0.8, 0.2, 1.0)),
    ("Yellow", Color::new(1.0, 0.85, 0.0, 1.0)),
    ("Blue", Color::new(0.3, 0.5, 1.0, 1.0)),
    ("Pink", Color::new(1.0, 0.4, 1.0, 1.0)),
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

// GTK's color dialog takes and returns gdk::RGBA
impl From<Color> for gdk::RGBA {
    fn from(c: Color) -> Self {
        gdk::RGBA::new(c.r, c.g, c.b, c.a)
    }
}

impl From<gdk::RGBA> for Color {
    fn from(c: gdk::RGBA) -> Self {
        Color::new(c.red(), c.green(), c.blue(), c.alpha())
    }
}

/// CSS rule of the window accent border for the given color.
fn window_border_css(color: Color) -> String {
    format!(
        "window.screen-snipper-bordered {{ border: {}px solid {}; }}",
        WINDOW_BORDER_WIDTH,
        color.hex(),
    )
}

/// Applies the chosen border color: repaints the windows, saves the config.
pub(super) fn apply_border_color(color: Color, border_css: &gtk::CssProvider) {
    border_css.load_from_string(&window_border_css(color));
    persist_config(|c| c.border_color = color);
}

/// Changes one setting in the config. Writing a whole in-memory copy is not an option:
/// one process has several editors open, and one copy would overwrite
/// another editor's changes.
pub(super) fn persist_config(update: impl FnOnce(&mut Config)) {
    let mut config = Config::load();
    update(&mut config);
    if let Err(e) = config.save() {
        report("Couldn't save the settings", &e);
    }
}

thread_local! {
    // Border color provider shared by every window of the process
    static BORDER_CSS: RefCell<Option<gtk::CssProvider>> = const { RefCell::new(None) };
}

/// Registers (once per process) the CSS of the palette presets and window border;
/// returns the border provider for repainting.
pub(super) fn shared_css(border_color: Color) -> gtk::CssProvider {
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
    for &(name, color) in COLOR_PALETTE {
        palette += &color_button_css(
            &format!("button.screen-snipper-color-{name}"),
            color,
            COLOR_POPOVER_BTN_SIZE,
        );
    }
    for (i, color) in border_palette().enumerate() {
        palette += &color_button_css(
            &format!("button.screen-snipper-border-{i}"),
            color,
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

pub(super) fn border_palette() -> impl Iterator<Item = Color> {
    BORDER_PALETTE.iter().map(|&(r, g, b)| Color::rgb8(r, g, b))
}

fn color_button_css(class: &str, color: Color, size: i32) -> String {
    // The check mark of the current choice is drawn in the text color
    let mark = if color.luminance() > LIGHT_SWATCH {
        "black"
    } else {
        "white"
    };
    format!(
        "{} {{ background: {}; color: {}; border-radius: 4px; min-width: {}px; min-height: {}px; padding: 0; }}",
        class,
        color.hex(),
        mark,
        size, size,
    )
}
