# Screen Snipper

Screen Snipper is a screenshot and annotation tool written in Rust for GNOME on
Wayland. Capture part of the screen, mark it up with a brush or a rectangle, and
combine multiple screenshots into one image on the collage board.

Run `screen-snipper` to take a screenshot. See [AGENTS.md](AGENTS.md) for other
modes, development commands, and an overview of the architecture. Developer
documentation is organized by topic in the [index](docs/README.md).

## Updating Screen Snipper on NixOS

The `nixos-config` repository uses `screen-snipper` as a flake input and defines
the package in `packages/screen-snipper.nix`. Follow the update procedure in
`docs/update-flake-inputs.md` in that repository (update → check → commit → switch →
push).
