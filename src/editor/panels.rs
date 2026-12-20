//! Editor header menu and bottom bar: tools, color, width, actions.
use gtk4 as gtk;
use gtk4::gio;
use gtk4::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

use super::style::{
    apply_border_color, border_palette, persist_config, COLOR_PALETTE, COLOR_POPOVER_BTN_SIZE,
};
use super::{ActiveTool, EditorState};
use crate::config::Config;

// Diameter of the current color swatch
const COLOR_SWATCH_SIZE: i32 = 16;
// Width preview line area (width, height)
const WIDTH_PREVIEW_SIZE: (i32, i32) = (20, 12);
// Bottom bar margins
const BAR_MARGIN_H: i32 = 12;
const BAR_MARGIN_V: i32 = 8;
// Narrowest gap between the tools and the destinations: in the narrowest window
// the two groups still read as two
const GROUP_GAP: i32 = 16;
// Available line widths
const LINE_WIDTHS: &[f64] = &[1.0, 2.0, 4.0, 8.0];
// Number of columns in the border palette grid
const BORDER_GRID_COLS: usize = 8;

/// Palette preset button: the color comes from its CSS class, the name is for the
/// tooltip and screen readers, which can't see the color.
fn color_button(name: &str, css_class: &str) -> gtk::Button {
    let btn = gtk::Button::builder()
        .tooltip_text(name)
        .css_classes([css_class])
        .build();
    btn.set_size_request(COLOR_POPOVER_BTN_SIZE, COLOR_POPOVER_BTN_SIZE);
    btn.update_property(&[gtk::accessible::Property::Label(name)]);
    btn
}

/// Header menu: copy the file path and the window border color (preset grid +
/// native "Custom Color…" picker).
pub(super) fn build_header_menu(
    state: Rc<RefCell<EditorState>>,
    border_css: &gtk::CssProvider,
    window: &libadwaita::ApplicationWindow,
) -> gtk::MenuButton {
    let menu_btn = gtk::MenuButton::builder()
        .icon_name("open-menu-symbolic")
        .tooltip_text("Main Menu")
        .build();

    let popover = gtk::Popover::new();
    let vbox = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(8)
        .margin_start(8)
        .margin_end(8)
        .margin_top(8)
        .margin_bottom(8)
        .build();

    let path_btn = gtk::Button::builder()
        .label("Copy File Path")
        .css_classes(["flat"])
        .build();
    {
        let state = state.clone();
        let popover = popover.downgrade();
        path_btn.connect_clicked(move |btn| {
            btn.clipboard()
                .set_text(&state.borrow().file_path.to_string_lossy());
            if let Some(p) = popover.upgrade() {
                p.popdown();
            }
        });
    }
    let folder_btn = gtk::Button::builder()
        .label("Show in Files")
        .css_classes(["flat"])
        .build();
    {
        let (state, popover, window) = (state.clone(), popover.downgrade(), window.downgrade());
        folder_btn.connect_clicked(move |_| {
            let file = gio::File::for_path(&state.borrow().file_path);
            gtk::FileLauncher::new(Some(&file)).open_containing_folder(
                window.upgrade().as_ref(),
                gio::Cancellable::NONE,
                |result| {
                    if let Err(e) = result {
                        eprintln!("Failed to show the file: {e}");
                    }
                },
            );
            if let Some(p) = popover.upgrade() {
                p.popdown();
            }
        });
    }
    vbox.append(&folder_btn);
    vbox.append(&path_btn);
    vbox.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    vbox.append(
        &gtk::Label::builder()
            .label("Window Border Color")
            .xalign(0.0)
            .css_classes(["caption-heading", "dim-label"])
            .build(),
    );

    let grid = gtk::Grid::builder()
        .row_spacing(6)
        .column_spacing(6)
        .build();

    for (i, color) in border_palette().enumerate() {
        let btn = color_button(&color.hex(), &format!("screen-snipper-border-{i}"));

        let border_css = border_css.clone();
        let popover = popover.downgrade();
        btn.connect_clicked(move |_| {
            apply_border_color(color, &border_css);
            if let Some(p) = popover.upgrade() {
                p.popdown();
            }
        });

        let col = (i % BORDER_GRID_COLS) as i32;
        let row = (i / BORDER_GRID_COLS) as i32;
        grid.attach(&btn, col, row, 1, 1);
    }

    vbox.append(&grid);

    // "Custom Color…" — native GtkColorDialog
    let custom_btn = gtk::Button::with_label("Custom Color…");
    {
        let border_css = border_css.clone();
        let popover = popover.downgrade();
        let window = window.downgrade();
        custom_btn.connect_clicked(move |_| {
            let (Some(popover), Some(window)) = (popover.upgrade(), window.upgrade()) else {
                return;
            };
            let dialog = gtk::ColorDialog::new();
            dialog.set_title("Window Border Color");
            dialog.set_with_alpha(false);
            let initial = gtk::gdk::RGBA::from(Config::load().border_color);
            let border_css = border_css.clone();
            dialog.choose_rgba(
                Some(&window),
                Some(&initial),
                gio::Cancellable::NONE,
                move |result| {
                    if let Ok(color) = result {
                        apply_border_color(color.into(), &border_css);
                    }
                },
            );
            popover.popdown();
        });
    }
    vbox.append(&custom_btn);
    vbox.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    let help_btn = gtk::Button::builder()
        .label("Help")
        .tooltip_text("F1")
        .action_name("app.help")
        .css_classes(["flat"])
        .build();
    {
        let popover = popover.downgrade();
        help_btn.connect_clicked(move |_| {
            if let Some(p) = popover.upgrade() {
                p.popdown();
            }
        });
    }
    vbox.append(&help_btn);

    popover.set_child(Some(&vbox));
    menu_btn.set_popover(Some(&popover));

    menu_btn
}

/// Bottom bar: the tools with their color and width on the left, where the picture
/// goes on the right. Also returns the color and width group, which Crop switches off.
pub(super) fn build_bottom_bar(
    state: Rc<RefCell<EditorState>>,
    board_btn: &gtk::Button,
    telegram_btn: Option<&gtk::Button>,
    copy_btn: &gtk::Button,
    copy_close_btn: &gtk::Button,
) -> (gtk::Box, gtk::Box) {
    let bar = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(8)
        .margin_start(BAR_MARGIN_H)
        .margin_end(BAR_MARGIN_H)
        .margin_top(BAR_MARGIN_V)
        .margin_bottom(BAR_MARGIN_V)
        .build();

    // --- Tool switcher: radio buttons of the `win.tool` action ---
    let tools = gtk::Box::builder().css_classes(["linked"]).build();
    for tool in [
        ActiveTool::Brush,
        ActiveTool::Rect,
        ActiveTool::Text,
        ActiveTool::Crop,
    ] {
        let (icon, tooltip) = match tool {
            ActiveTool::Brush => ("screen-snipper-brush-symbolic", "Brush"),
            ActiveTool::Rect => ("screen-snipper-rectangle-symbolic", "Rectangle"),
            ActiveTool::Text => ("screen-snipper-text-symbolic", "Text"),
            ActiveTool::Crop => ("screen-snipper-crop-symbolic", "Crop"),
        };
        tools.append(
            &gtk::ToggleButton::builder()
                .icon_name(icon)
                .tooltip_text(tooltip)
                .action_name("win.tool")
                .action_target(&tool.name().to_variant())
                .build(),
        );
    }
    bar.append(&tools);

    bar.append(&gtk::Separator::new(gtk::Orientation::Vertical));

    let mark_options = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    bar.append(&mark_options);

    // --- Color picker (MenuButton + Popover) ---
    // The current color swatch is drawn by its own widget, not CSS: a CSS provider
    // is global to the process and would repaint the swatches in every editor
    let swatch = gtk::DrawingArea::builder()
        .content_width(COLOR_SWATCH_SIZE)
        .content_height(COLOR_SWATCH_SIZE)
        .build();
    {
        let state = state.clone();
        swatch.set_draw_func(move |_, cr, w, h| {
            state.borrow().brush.color().opaque().set_source(cr);
            cr.arc(
                w as f64 / 2.0,
                h as f64 / 2.0,
                w.min(h) as f64 / 2.0,
                0.0,
                std::f64::consts::TAU,
            );
            let _ = cr.fill();
        });
    }
    // Line of the current width and color next to the number: the width is read
    // at a glance, as the color is from the swatch
    let width_preview = gtk::DrawingArea::builder()
        .content_width(WIDTH_PREVIEW_SIZE.0)
        .content_height(WIDTH_PREVIEW_SIZE.1)
        .valign(gtk::Align::Center)
        .build();
    {
        let state = state.clone();
        width_preview.set_draw_func(move |_, cr, w, h| {
            let brush = &state.borrow().brush;
            brush.color().opaque().set_source(cr);
            cr.set_line_width(brush.width().min(h as f64));
            cr.set_line_cap(cairo::LineCap::Round);
            let (y, r) = (h as f64 / 2.0, brush.width().min(h as f64) / 2.0);
            cr.move_to(r, y);
            cr.line_to(w as f64 - r, y);
            let _ = cr.stroke();
        });
    }
    let color_btn = gtk::MenuButton::builder()
        .child(&swatch)
        .tooltip_text("Color")
        .build();

    // Popover with the color grid
    let popover = gtk::Popover::new();
    let color_grid = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(6)
        .margin_start(6)
        .margin_end(6)
        .margin_top(6)
        .margin_bottom(6)
        .build();

    for &(name, color) in COLOR_PALETTE {
        let btn = color_button(name, &format!("screen-snipper-color-{name}"));

        let state = state.clone();
        let popover = popover.downgrade();
        let (swatch, width_preview) = (swatch.downgrade(), width_preview.downgrade());
        btn.connect_clicked(move |_| {
            state.borrow_mut().brush.set_color(color);
            persist_config(|c| c.color = color);
            for preview in [swatch.upgrade(), width_preview.upgrade()]
                .into_iter()
                .flatten()
            {
                preview.queue_draw();
            }
            if let Some(popover) = popover.upgrade() {
                popover.popdown();
            }
        });
        color_grid.append(&btn);
    }

    popover.set_child(Some(&color_grid));
    color_btn.set_popover(Some(&popover));
    mark_options.append(&color_btn);

    // --- Width (MenuButton + Popover) ---
    let current_width = state.borrow().brush.width();

    let width_label = gtk::Label::new(Some(&format!("{}px", current_width as i32)));
    let width_content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    width_content.append(&width_preview);
    width_content.append(&width_label);
    let width_btn = gtk::MenuButton::builder()
        .child(&width_content)
        .always_show_arrow(true)
        .tooltip_text("Width")
        .build();

    let width_popover = gtk::Popover::new();
    let width_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(4)
        .margin_start(6)
        .margin_end(6)
        .margin_top(6)
        .margin_bottom(6)
        .build();

    for line_width in LINE_WIDTHS {
        let label = format!("{}px", *line_width as i32);
        let btn = gtk::Button::with_label(&label);

        let w = *line_width;
        let state = state.clone();
        let (width_label, width_preview) = (width_label.downgrade(), width_preview.downgrade());
        let width_popover = width_popover.downgrade();
        btn.connect_clicked(move |_| {
            state.borrow_mut().brush.set_width(w);
            persist_config(|c| c.width = w);
            if let Some(label) = width_label.upgrade() {
                label.set_label(&format!("{}px", w as i32));
            }
            if let Some(preview) = width_preview.upgrade() {
                preview.queue_draw();
            }
            if let Some(popover) = width_popover.upgrade() {
                popover.popdown();
            }
        });
        width_box.append(&btn);
    }

    width_popover.set_child(Some(&width_box));
    width_btn.set_popover(Some(&width_popover));
    mark_options.append(&width_btn);

    // Spacer — pushes the destinations to the right
    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    spacer.set_size_request(GROUP_GAP, -1);
    bar.append(&spacer);

    // --- Where the picture goes: other windows and apps, then the clipboard ---
    bar.append(board_btn);
    if let Some(telegram_btn) = telegram_btn {
        bar.append(telegram_btn);
    }
    bar.append(copy_btn);
    bar.append(copy_close_btn);

    (bar, mark_options)
}
