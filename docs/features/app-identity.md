---
title: Application name, icons, and installation
description: How Screen Snipper uses its names, where the desktop file and icons live, where the application icon comes from, and how nixos-config installs the application. Read this when renaming the application, changing its icon, adding a UI icon, or updating the package.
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
  instance. It also names the desktop file and application icon. Windows use
  this ID to look up their icon.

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
  sizes. The group's `project-icons` repository contains the design and generates
  the original `icons/screen-snipper.png`. This repository holds the copies that
  the package installs. When the original changes, regenerate all sizes from a
  sibling checkout of `project-icons` by running this loop.

  ```bash
  for d in data/icons/hicolor/*x*/apps; do
    s=${d#data/icons/hicolor/}; s=${s%%/*}
    magick ../project-icons/icons/screen-snipper.png -resize "$s" "$d/dev.screensnipper.app.png"
  done
  ```

  The output filename uses the value of `APP_ID` followed by `.png`.

When you run `cargo run`, the application finds the icons in `data/icons` via
`icon_search_candidates` in [src/main.rs](../../src/main.rs). These directories
go ahead of the system icon paths, so a build run from the sources shows its own
icons even when an installed version has icons with the same names.

### Installation

In `nixos-config`, `packages/screen-snipper.nix` builds the binary, installs the
desktop file, and copies `data/icons`. The `screen-snipper` flake input uses
`flake = false`, and `flake.lock` pins the source revision.

`home/gnome.nix` defines the keyboard shortcut. Each user's `favoriteApps` list
in `users/<name>/default.nix` controls the dock launcher. For the update procedure,
see `docs/update-flake-inputs.md` in `nixos-config`.

## Invariants

- **Keep filenames in `data/` consistent with `APP_ID` and `APP_NAME`.** GNOME
  uses the application ID to match a window to its launcher and icon. If the
  desktop file or application icon has a different name, the dock shows an
  unnamed window with a generic icon.
- **Coordinate `APP_ID` changes across both repositories.** Rename the desktop
  file and PNGs here. In `nixos-config`, update the desktop file path in the
  package and the dock launchers when you bump the input. If the command also
  changes, update the keyboard shortcut at the same time. Until then,
  `flake.lock` keeps the system on the previous commit.
- **Use only standard hicolor sizes for the application icon.** GNOME ignores
  directories for nonstandard sizes, including the original size in `project-icons`.
- **Keep all desktop assets in `data/`.** The package installs them from this
  repository without fetching files from other repositories.

## Rationale

Linux distributions and Flathub typically take the desktop file and application
icon from the application's source tree. Keeping the icon here also ensures that
`cargo run` shows the same icon as the installed application.

Like the project's GitLab avatar, the icon in this repository is a published
copy. Issue project-icons#1 tracks adding an automated check to compare it with
the original.
