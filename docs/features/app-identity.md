---
title: Application name, icons, and installation
description: How Screen Snipper uses its names, where the desktop file and icons live, where the application icon comes from, and what the NixOS configuration that installs the application relies on. Read this when renaming the application, changing its icon, adding a UI icon, or updating the package.
tags: [packaging, icons, desktop]
---

## How it works

### Names

The repository is called `screen-snipper`. The interface displays **Screen Snipper**.

- The package name in [Cargo.toml](../../Cargo.toml) sets the command name.
- `APP_NAME` in [src/main.rs](../../src/main.rs) names the screenshot directory
  (`paths::screenshots_dir`) and the configuration directory (`config::config_path`).
  Screenshot filenames and UI icon names also use it as a prefix.
- `APP_ID` in the same file sets the D-Bus name that enforces a single running
  instance. It also names the desktop file and application icon. GNOME matches
  a window to its desktop file by this ID and takes the icon from there.

The desktop file at `data/<APP_ID>.desktop` defines the name in the applications
menu, the launch command, the icon, and the **Collage Board** action in the
launcher's context menu.

### Icons

The package installs the entire `data/icons/hicolor/` directory.

- **UI icons** follow the pattern `scalable/actions/<APP_NAME>-*-symbolic.svg`.
  The code looks up these Adwaita-style symbolic icons by name. They come from
  GNOME's icon-development-kit (CC0). For new icons, use the `icons/` directory
  in the `Teams/Design/icon-development-kit` repository on gitlab.gnome.org.
- **Application icons** live at `<size>/apps/<APP_ID>.png` in standard hicolor
  sizes. The [512×512 PNG](../../data/icons/hicolor/512x512/apps/dev.screensnipper.app.png)
  is the source for the smaller icons. After replacing it, regenerate them
  with ImageMagick from the repository root.

  ```bash
  root=data/icons/hicolor
  icon=dev.screensnipper.app.png
  for size in 48x48 64x64 128x128 256x256; do
    magick "$root/512x512/apps/$icon" -resize "$size" -strip "$root/$size/apps/$icon"
  done
  ```

  Check the 48×48 icon on both light and dark backgrounds. The area around
  the window and pencil should be transparent so the dock shows through.

When you run `cargo run`, the application finds the icons in `data/icons` via
`icon_search_candidates` in [src/main.rs](../../src/main.rs). These directories
go ahead of the system icon paths, so a build run from the sources shows its own
icons even when an installed version has icons with the same names.

### Installation

The owner's personal NixOS configuration (checkout `~/nixos-config-personal`)
packages the application from this repository: it builds the binary, installs the
desktop file, and copies `data/icons`. Its lock file pins the source revision. It
also owns the keyboard shortcut and the entries in the dock and the app folder. To
update the installed application, publish the change on `main` of this repository and
run `nix-host update screen-snipper` there. The command changes only the lock file:
commit it, then switch the system. The **Screen Snipper** section of its desktop
documentation has the details.

## Invariants

- **Keep filenames in `data/` consistent with `APP_ID` and `APP_NAME`.** GNOME
  uses the application ID to match a window to its launcher and icon. If the
  desktop file or application icon has a different name, the dock shows an
  unnamed window with a generic icon.
- **Coordinate `APP_ID` changes with the NixOS configuration.** Rename the desktop
  file and PNGs here. There, update every mention of the old ID when you bump the
  input: the package, the dock, and the app folder. If the command also changes,
  update the keyboard shortcut at the same time. Until then, the lock file keeps
  the system on the previous commit.
- **Wrap the binary with `wrapGAppsHook4` in the package.** GTK aborts the whole
  process when it cannot find its own GSettings schemas, which the dialog behind
  **Window Border Color…** reads. The environment of a program started with a GNOME
  keyboard shortcut does not contain them.
- **Use only standard hicolor sizes for the application icon.** GNOME ignores
  directories for nonstandard sizes.
- **Keep all desktop assets in `data/`.** The package installs them from this
  repository without fetching files from other repositories.

## Rationale

Linux distributions and Flathub typically take the desktop file and application
icon from the application's source tree.
