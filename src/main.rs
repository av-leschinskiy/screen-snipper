//! CLI and the single app instance: launch commands are forwarded to the main process.
mod board;
mod capture;
mod clipboard;
mod color;
mod config;
mod editor;
mod files;
mod geometry;
mod help;
mod paths;
mod tools;
mod view;

use clap::{Parser, Subcommand};
use gtk4 as gtk;
use gtk4::prelude::*;

/// Failures end as text in a toast or on stderr, so the type of the cause is not kept.
/// Add what was being done with `format!` where the cause alone would not explain it.
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// App name: screenshots folder, config directory, file prefix.
const APP_NAME: &str = "screen-snipper";
/// App id: D-Bus name of the single instance, desktop file and icon (data/).
const APP_ID: &str = "dev.screensnipper.app";

#[derive(Parser)]
#[command(about = "Screenshots with annotations for GNOME/Wayland")]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Open a PNG in the editor
    Edit {
        /// Path to the PNG
        path: std::path::PathBuf,
    },
    /// Open the collage board: paste screenshots from the clipboard and arrange them
    Board,
}

fn main() -> gtk4::glib::ExitCode {
    // Parsed here for --help and argument errors in the launching terminal;
    // the command itself runs in the command-line handler of the main instance
    Cli::parse();

    // The Tokio reactor is needed by zbus/ashpd (D-Bus I/O).
    // The GLib executor polls futures, but zbus I/O uses the Tokio reactor.
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .expect("failed to create tokio runtime");
    let _guard = rt.enter();

    // One instance per session: a second launch forwards its arguments to the main
    // process, so the editor sees the board window and puts the screenshot on it directly
    let app = libadwaita::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();

    // Register the app icon paths. IconTheme searches the system XDG paths
    // (/usr/share/icons etc.) by default. The application's own directories go
    // ahead of them: a build run from the sources shows its own icons, not those
    // of an installed version with the same names.
    app.connect_startup(|app| {
        editor::register_accels(app);
        board::register_accels(app);
        help::register(app);
        if let Some(display) = gtk::gdk::Display::default() {
            let theme = gtk::IconTheme::for_display(&display);
            let mut paths: Vec<_> = icon_search_candidates()
                .into_iter()
                .filter(|candidate| candidate.is_dir())
                .collect();
            paths.extend(theme.search_path());
            let paths: Vec<_> = paths.iter().map(std::path::PathBuf::as_path).collect();
            theme.set_search_path(&paths);
        }
    });

    app.connect_command_line(|app, cmdline| {
        // Arguments were already parsed in the launching process
        let Ok(cli) = Cli::try_parse_from(cmdline.arguments()) else {
            return 1;
        };
        match cli.command {
            None => capture::start_capture(app, {
                let app = app.clone();
                move |path| {
                    if let Err(e) =
                        editor::open_editor(&app, path, editor::EditorOptions::captured_image())
                    {
                        eprintln!("{e}");
                    }
                }
            }),
            Some(Commands::Edit { path }) => {
                // A relative path is relative to the launching process directory
                let path = cmdline.cwd().map_or(path.clone(), |cwd| cwd.join(&path));
                if let Err(e) =
                    editor::open_editor(app, path, editor::EditorOptions::existing_image())
                {
                    // stderr of the terminal that launched the command, not of the main process
                    cmdline.printerr_literal(&format!("{e}\n"));
                    return 1;
                }
            }
            Some(Commands::Board) => {
                board::open_board(app);
            }
        }
        0
    });

    app.run()
}

/// Candidate icon directories to check at startup.
/// Returns hicolor roots (without the `/hicolor/...` suffix) — IconTheme
/// handles the `hicolor/scalable/apps/...` layout itself.
fn icon_search_candidates() -> Vec<std::path::PathBuf> {
    let mut paths = Vec::new();

    // Running from the project root (cargo run).
    paths.push(std::path::PathBuf::from("data/icons"));

    // Next to the executable: target/debug/screen-snipper → ../../data/icons.
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            paths.push(dir.join("../../data/icons"));
            paths.push(dir.join("../share/icons"));
        }
    }

    paths
}
