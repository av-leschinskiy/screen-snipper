//! User guide: `help/` (guide.md and its images) built into the binary and
//! opened as an HTML page in the default browser (F1). Facts that live in code — shortcuts and the
//! screenshots folder — are filled in when the guide opens, not written in it.
use gtk4 as gtk;
use gtk4::gio;
use gtk4::prelude::*;

use crate::report::report;

// The whole folder: an image added next to guide.md ships without listing it in code
static USER_DOCS: include_dir::Dir = include_dir::include_dir!("$CARGO_MANIFEST_DIR/help");
const GUIDE_FILE: &str = "guide.md";
const SHORTCUTS_MARKER: &str = "<!-- shortcuts -->";
const SCREENSHOTS_DIR_MARKER: &str = "<!-- screenshots-dir -->";

/// Every keyboard shortcut: action, keys, description in the guide. Registration, the
/// guide and the tooltips take the keys from here.
///
/// GTK matches shortcuts against the Latin layout, but with Shift only in the current
/// one, so Ctrl+Shift+Z in the Russian layout is a separate entry. It is the same key,
/// so the user sees only the Latin one.
const SHORTCUTS: &[(&str, &[&str], &str)] = &[
    ("win.undo", &["<Control>z"], "Undo"),
    (
        "win.redo",
        &[
            "<Control><Shift>z",
            "<Control><Shift>Cyrillic_ya",
            "<Control>y",
        ],
        "Redo",
    ),
    (
        "win.copy",
        &["<Control>c"],
        "Copy the screenshot with the drawing",
    ),
    (
        "win.copy-and-close",
        &["<Control><Shift>c", "<Control><Shift>Cyrillic_es"],
        "Copy the screenshot with the drawing and close the window",
    ),
    ("win.save", &["<Control>s"], "Save without closing"),
    (
        "win.actual-size",
        &["<Control>0"],
        "Switch between fit and actual size",
    ),
    (
        "win.zoom-in",
        &["<Control>plus", "<Control>equal", "<Control>KP_Add"],
        "Zoom in",
    ),
    (
        "win.zoom-out",
        &["<Control>minus", "<Control>KP_Subtract"],
        "Zoom out",
    ),
    ("win.paste", &["<Control>v"], "Paste an image on the board"),
    (
        "win.delete",
        &["Delete"],
        "Remove the selected mark or board piece",
    ),
    ("app.help", &["F1"], "Open this guide"),
];

const PAGE_STYLE: &str = "
:root { color-scheme: light dark; --fg: #1e1e1e; --bg: #fafafa; --muted: #6b6b6b; --line: #dcdcdc; }
@media (prefers-color-scheme: dark) { :root { --fg: #e8e8e8; --bg: #242424; --muted: #a0a0a0; --line: #3d3d3d; } }
body { margin: 0; background: var(--bg); color: var(--fg); font: 16px/1.55 system-ui, sans-serif; }
main { max-width: 42rem; margin: 0 auto; padding: 2.5rem 1rem 4rem; }
h1 { font-size: 2rem; line-height: 1.2; margin: 0 0 1rem; }
h2 { font-size: 1.25rem; margin: 2.25rem 0 0.5rem; }
code, kbd { font: 0.9em ui-monospace, monospace; }
kbd { padding: 0.05em 0.35em; border: 1px solid var(--line); border-radius: 4px; }
table { border-collapse: collapse; width: 100%; }
th, td { text-align: left; padding: 0.4rem 0.75rem 0.4rem 0; border-bottom: 1px solid var(--line); }
th { color: var(--muted); font-weight: 600; }
img { display: block; max-width: 100%; height: auto; margin: 1.25rem 0; }
";

pub fn register(app: &libadwaita::Application) {
    let action = gio::SimpleAction::new("help", None);
    {
        let app = app.downgrade();
        action.connect_activate(move |_, _| {
            if let Some(app) = app.upgrade() {
                show(&app);
            }
        });
    }
    app.add_action(&action);
    for (action, keys, _) in SHORTCUTS {
        app.set_accels_for_action(action, keys);
    }
}

/// The keys of an action for a tooltip, as GTK names them: "Ctrl+Z".
pub fn keys(action: &str) -> String {
    let (_, keys, _) = SHORTCUTS
        .iter()
        .find(|(name, ..)| *name == action)
        .expect("the action has a shortcut");
    labels(keys).join(" / ")
}

fn show(app: &libadwaita::Application) {
    let markdown = fill(
        guide(),
        &shortcuts_table(),
        &crate::paths::screenshots_dir().display().to_string(),
    );
    let dir = gtk::glib::user_cache_dir()
        .join(crate::APP_NAME)
        .join("guide");
    let path = dir.join("guide.html");
    // Images are referenced by relative paths, so they go next to the page
    let written = std::fs::create_dir_all(&dir)
        .and_then(|()| USER_DOCS.extract(&dir))
        .and_then(|()| std::fs::write(&path, to_html(&markdown)));
    if let Err(e) = written {
        report("Couldn't write the guide", &e);
        return;
    }
    // The launch finishes asynchronously: without a hold the app could exit
    // first if its last window closes right after F1
    let hold = app.hold();
    // A local file goes through FileLauncher: UriLauncher is for links and
    // fails to hand a file:// URI over to the browser
    gtk::FileLauncher::new(Some(&gio::File::for_path(&path))).launch(
        app.active_window().as_ref(),
        gio::Cancellable::NONE,
        move |result| {
            drop(hold);
            if let Err(e) = result {
                report("Couldn't open the guide", &e);
            }
        },
    );
}

fn guide() -> &'static str {
    USER_DOCS
        .get_file(GUIDE_FILE)
        .and_then(|f| f.contents_utf8())
        .expect("help/guide.md is embedded")
}

/// Replaces the markers with facts taken from code.
fn fill(guide: &str, shortcuts: &str, screenshots_dir: &str) -> String {
    guide
        .replace(SHORTCUTS_MARKER, shortcuts)
        .replace(SCREENSHOTS_DIR_MARKER, &format!("`{screenshots_dir}`"))
}

/// Markdown table of the shortcuts.
fn shortcuts_table() -> String {
    let mut table = String::from("| Action | Keys |\n| --- | --- |\n");
    for (_, keys, description) in SHORTCUTS {
        let keys: Vec<String> = labels(keys)
            .iter()
            .map(|label| format!("<kbd>{label}</kbd>"))
            .collect();
        table += &format!("| {description} | {} |\n", keys.join(" or "));
    }
    table
}

fn labels(keys: &[&str]) -> Vec<String> {
    keys.iter()
        .filter(|key| !key.contains("Cyrillic"))
        .filter_map(|key| gtk::accelerator_parse(*key))
        .map(|(key, mods)| gtk::accelerator_get_label(key, mods).into())
        .collect()
}

fn to_html(markdown: &str) -> String {
    let parser = pulldown_cmark::Parser::new_ext(markdown, pulldown_cmark::Options::ENABLE_TABLES);
    let mut body = String::new();
    pulldown_cmark::html::push_html(&mut body, parser);
    format!(
        "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>Screen Snipper Guide</title><style>{PAGE_STYLE}</style></head>\
         <body><main>{body}</main></body></html>\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_guide_has_both_markers() {
        assert!(guide().contains(SHORTCUTS_MARKER));
        assert!(guide().contains(SCREENSHOTS_DIR_MARKER));
    }

    #[test]
    fn test_fill_and_render() {
        let md = fill(
            "# Guide\n\n<!-- shortcuts -->\n\nFiles: <!-- screenshots-dir -->",
            "| Action | Keys |\n| --- | --- |\n| Undo | <kbd>Ctrl+Z</kbd> |\n",
            "/home/u/Pictures",
        );
        let html = to_html(&md);
        assert!(html.contains("<table>"));
        assert!(html.contains("<kbd>Ctrl+Z</kbd>"));
        assert!(html.contains("<code>/home/u/Pictures</code>"));
        assert!(!html.contains("<!--"));
    }
}
