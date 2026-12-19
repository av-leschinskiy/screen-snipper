# AGENTS.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project

Screen Snipper is a screenshot and annotation tool written in Rust for GNOME on Wayland.
The command name, application ID, screenshot directory, and configuration follow the
`APP_NAME` and `APP_ID` constants in `src/main.rs`. Before 2026-10-11, the
application was called `snip`. It does not migrate data from the old installation.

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
cargo clippy             # Lint
cargo fmt                # Format the code
nix flake check          # Run what CI runs: fmt, clippy, the release build with tests, and the docs check
python3 scripts/check-docs.py search . --tags  # List documentation topics
python3 scripts/check-docs.py check .          # Check documentation atoms and links
```

Build inside `nix develop`. The build requires pkg-config and the GTK4 libraries from the Nix shell. The shell also provides Python with PyYAML for the documentation checker.

## Architecture

Each module in `src/` begins with a `//!` comment describing its purpose.
Keep `color`, `geometry`, `view`, `editor/document`, `editor/state`, `board/model`, `board/render`, and `tools` independent of GTK.
The window modules (`editor/mod`, `board/mod`, and `board/canvas`) connect this logic to widgets.

### Implementation patterns

- **GTK state.** GTK closures share ownership of `EditorState` through `Rc<RefCell<EditorState>>`. The `RefCell` provides interior mutability.
- **Async I/O.** A Tokio runtime supports D-Bus I/O for zbus and ashpd. Futures run on the GLib executor through `glib::spawn_future_local`. Slow file work runs on a worker thread through `gio::spawn_blocking`: the editor draws the picture on the main thread and hands only its pixels to the worker that encodes and writes the PNG. A window closed with unsaved changes hides at once and is destroyed when the file is written.
- **Annotation tools.** New tools implement the `Annotation` trait and its `draw(cr)` method. `BrushTool` is a state machine whose `release()` method returns `Option<Stroke>`.
- **Coordinates.** The editor scales the canvas. Convert pointer coordinates to image coordinates with `screen_to_image` in `src/editor/mod.rs`, which applies the `View` from `src/view.rs`.
- **Single instance.** All windows share one long-lived process (`src/main.rs`), so **Add to Board** can send an image directly to the open board. Calling `app.quit()` would close every window, including the board. Resolve relative paths against the invoking process's working directory. Handlers must hold weak references to their window and ancestor widgets. GTK4 leaves reference cycles intact on close, which would keep both the window and its image in memory. Dynamic CSS applies process-wide. Use one provider for shared settings and draw per-window state, such as brush color, in the widget.
- **Application identity.** See the [guide to the name, icons, desktop file, and installation](docs/features/app-identity.md).
- **Errors.** Functions that can fail in more than one way return `error::Result`, so `?` works on I/O, Cairo, GLib, and portal errors alike. Add what was being done with `.context(...)` where the cause alone would not explain the failure. Show the error in a toast when a window exists. Otherwise, print it to stderr.
- **Testable logic.** Add GTK-independent behavior and its tests to the logic modules. Keep window handlers focused on widget interactions.
- **Keyboard shortcuts.** Use `win.*` window actions and the module's `register_accels` function. GTK matches Latin-letter shortcuts across keyboard layouts. See `editor::register_accels` for exceptions involving Shift.
- **Collage board.** Drawing takes place in the regular editor after **Combine**. On Wayland, the source process owns the clipboard, so its contents disappear when that process exits. Windows, an active capture (`start_capture` in `src/capture.rs`), and ownership of clipboard content (`hold_while_clipboard_is_ours` in `src/clipboard.rs`) keep the process alive. If the last window closes while the application owns the clipboard, the process keeps running until another application takes ownership.

## Documentation

`docs/` holds developer documentation as atoms. Each atom answers one enduring question and is found by its tags. Follow the [documentation conventions](docs/conventions/documentation.md).

- Before editing, and again whenever the scope changes, run `python3 scripts/check-docs.py search . --tags`. Then search with the few tags that name the task, for example `python3 scripts/check-docs.py search . --tag icons --tag packaging`. Read every relevant atom and follow its links. If no match fits, scan the [topic index](docs/README.md).
- Update affected atoms alongside the code. Add an atom for a rule, invariant, or design decision that the code alone cannot explain and no atom holds. Name the atoms you relied on in the change description.
- After editing `docs/`, run `python3 scripts/check-docs.py generate .` and `python3 scripts/check-docs.py check .`. Commit the generated index and Obsidian views with the change.

Keep the user guide in `help/guide.md`, outside the atom collection and in English to match the interface. The binary embeds the guide, and F1 opens it through `src/help.rs`. Use placeholders for values defined in code, such as shortcuts and the screenshot directory. `help.rs` fills them in when the guide opens. When adding an action with a shortcut, add it to `SHORTCUTS` in that file. The binary embeds the entire `help/` directory, including `help/images/`. Capture window screenshots with the current version and compress them using `oxipng`.

## Decision history

Git holds the decision history. Dated specifications and plans are working materials, so keep them outside `docs/`, which the checker reserves for atoms. For the current design, consult the code and the atoms.

## Conventions

- Write code comments and interface text in English.
- Use `type: description` for commit messages. Types include `feat`, `fix`, `refactor`, `docs`, and `test`.
- Handle errors that can occur in practice and keep the implementation simple.
- Put tests in their modules under `#[cfg(test)]`.
