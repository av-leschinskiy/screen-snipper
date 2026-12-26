//! Editor palette and CSS: brush color presets, window accent border.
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
pub(super) fn apply_border_color(color: Color) {
    BORDER_CSS.with_borrow(|css| {
        if let Some(css) = css {
            css.load_from_string(&window_border_css(color));
        }
    });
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

/// Registers (once per process) the CSS of the palette presets and window border.
pub(super) fn register_css(border_color: Color) {
    if BORDER_CSS.with_borrow(|css| css.is_some()) {
        return;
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
        palette += &color_button_css(&format!("button.screen-snipper-color-{name}"), color);
    }
    let palette_css = gtk::CssProvider::new();
    palette_css.load_from_string(&palette);
    add(&palette_css);

    let border_css = gtk::CssProvider::new();
    border_css.load_from_string(&window_border_css(border_color));
    add(&border_css);
    BORDER_CSS.set(Some(border_css));
}

fn color_button_css(class: &str, color: Color) -> String {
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
        COLOR_POPOVER_BTN_SIZE,
        COLOR_POPOVER_BTN_SIZE,
    )
}
