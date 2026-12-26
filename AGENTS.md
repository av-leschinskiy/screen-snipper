# AGENTS.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project

Screen Snipper is a screenshot and annotation tool written in Rust for GNOME on Wayland.
The package name in `Cargo.toml` sets the command name. Directories, icons, and the
application ID follow `APP_NAME` and `APP_ID` in `src/main.rs`.

- `screen-snipper` captures a screenshot through the XDG Desktop Portal. Select a region to crop the image and open it in the editor.
- `screen-snipper edit <path>` opens an existing PNG in the editor.
- `screen-snipper board` opens the collage board. Paste images with Ctrl+V, arrange them with the mouse, and select **Combine** to open the combined image in the editor.

## Commands

```bash
nix develop              # Enter the development shell with GTK4, Cairo, and libadwaita
cargo build              # Build the application
cargo run                # Capture a screenshot
cargo run -- edit <path> # Edit an existing image
cargo run -- board       # Open the collage board
cargo test               # Run all tests
cargo test <test_name>   # Run a single test
cargo clippy --all-targets -- --deny warnings  # Lint as CI does
cargo fmt                # Format the code
nix flake check          # Run what CI runs: fmt, clippy, the package with its tests, and the docs check
doc-atoms tags           # List documentation topics
doc-atoms check          # Check documentation atoms and links
```

Build inside `nix develop`. The build requires pkg-config and the GTK4 libraries from the Nix shell. The shell also provides the pinned `doc-atoms` checker.

All launches share one process, so `cargo run` hands its command over to an installed Screen Snipper that is still running, and the old code runs. Close its windows first, and copy something in another application if a screenshot from it is still on the clipboard: until then the process stays (see Process lifetime). For `edit` and `board`, a private bus also works: `dbus-run-session -- cargo run -- board`. It still uses the real configuration and screenshot directory.

## Architecture

Each module in `src/` begins with a `//!` comment describing its purpose.
Keep `color`, `geometry`, `view`, `editor/document`, `editor/state`, `board/model`, `board/render`, and `tools` independent of GTK.
The other modules in `editor/` and `board/` connect this logic to widgets.

### Implementation patterns

- **Async I/O.** Futures run on the GLib main loop through `glib::spawn_future_local`. GIO makes the D-Bus call to the portal (`src/capture.rs`), so no other async runtime is needed. Files are read and written on the main thread. Saving a screenshot takes about 20 ms, half a second at worst, and all windows wait for it; in return, a save in progress needs no state of its own.
- **Single instance.** All windows share one long-lived process (`src/main.rs`), so **Add to Board** can send an image directly to the open board. Calling `app.quit()` would close every window, including the board. Resolve relative paths against the invoking process's working directory. Handlers must hold weak references to their window and ancestor widgets. GTK4 leaves reference cycles intact on close, which would keep both the window and its image in memory. Dynamic CSS applies process-wide. Use one provider for shared settings and draw per-window state, such as brush color, in the widget.
- **Closing.** `close()` on a window saves or asks about unsaved work. `destroy()` does neither: call it once that is decided.
- **Leaving the editor.** Copy, save, and **Add to Board** take the image from `Editor::picture()`. It ends typing and refuses while a gesture is in progress. A way out that first asks `is_dirty()`, like closing and Telegram, must call `finish_text()` before that: typed text is not in the document yet.
- **Gestures.** `Gesture` in `src/editor/state.rs` holds everything about the press, drag, or typing in progress. Keep its data out of the tools and the window, so that ending or cancelling a gesture is one assignment.
- **Application identity.** See the [guide to the name, icons, desktop file, and installation](docs/features/app-identity.md).
- **Errors.** Functions that can fail in more than one way return `crate::Result`, so `?` works on I/O, Cairo, GLib, and portal errors alike. Add what was being done with `.map_err(|e| format!(...))` where the cause alone would not explain the failure. Show the error where the user looks. Work of a window ends in its own toast. For the rest, call `report` (`src/report.rs`): it shows a toast in the focused window or a system notification, since nobody sees the stderr of an application started with a shortcut. `edit` answers in the terminal that launched it. The draw functions, which run for every frame, print only to stderr.
- **Testable logic.** Add GTK-independent behavior and its tests to the logic modules. Keep window handlers focused on widget interactions.
- **Keyboard shortcuts.** Use `win.*` window actions and list their keys in `SHORTCUTS` in `src/help.rs`. The guide shows them from there, and tooltips take them through `help::keys`. GTK matches Latin-letter shortcuts across keyboard layouts, except with Shift: see the comment at the table.
- **Process lifetime.** Windows, an active capture (`start_capture` in `src/capture.rs`), the launch of the guide (`src/help.rs`) and of Telegram, and ownership of a copied image (`hold_while_clipboard_is_ours` in `src/clipboard.rs`) keep the process alive. On Wayland, the source process owns the clipboard. After it exits, GNOME offers only the PNG, without the other formats. If the last window closes while a copied image is on the clipboard, the process keeps running until another application takes ownership.

## Documentation

`docs/` holds developer documentation as atoms. Each atom answers one enduring question and is found by its tags. Follow the [documentation conventions](docs/conventions/documentation.md).

- Before editing, and again whenever the scope changes, run `doc-atoms tags`. Then search with the few tags that name the task, for example `doc-atoms search icons packaging`. Read every relevant atom and follow its links. If no match fits, scan the [topic index](docs/README.md).
- Update affected atoms alongside the code. Add an atom for a rule, invariant, or design decision that the code alone cannot explain and no atom holds. Name the atoms you relied on in the change description.
- After editing `docs/`, run `doc-atoms generate` and `doc-atoms check`. Commit the generated index and Obsidian views with the change.

Keep the user guide in `help/guide.md`, outside the atom collection and in English to match the interface. The binary embeds the guide, and F1 opens it through `src/help.rs`. Use placeholders for values defined in code, such as shortcuts and the screenshot directory. `help.rs` fills them in when the guide opens. The binary embeds the entire `help/` directory, including `help/images/`. Capture window screenshots with the current version and compress them using `oxipng`.

## Decision history

Git holds the decision history. Dated specifications and plans are working materials, so keep them outside `docs/`, which the checker reserves for atoms. For the current design, consult the code and the atoms.

## Conventions

- Write code comments and interface text in English.
- Use `type: description` for commit messages. Types include `feat`, `fix`, `refactor`, `docs`, and `test`.
- Handle errors that can occur in practice and keep the implementation simple.
- Put tests in their modules under `#[cfg(test)]`.
