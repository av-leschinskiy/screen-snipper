{
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  };

  outputs = { nixpkgs, ... }:
    let
      system = "x86_64-linux";
      pkgs = nixpkgs.legacyPackages.${system};
      inherit (pkgs) lib;
      manifest = (lib.importTOML ./Cargo.toml).package;

      # Libraries the binary links against
      libraries = with pkgs; [
        gtk4
        libadwaita
        glib
        cairo
        pango
        gdk-pixbuf
        graphene
      ];

      docAtoms = pkgs.callPackage ./vendor/doc-atoms { };

      # What the Rust build reads; help/ is embedded in the binary
      rustSrc = lib.fileset.toSource {
        root = ./.;
        fileset = lib.fileset.unions [
          ./Cargo.toml
          ./Cargo.lock
          ./src
          ./help
        ];
      };

      # Release build with the tests. The installed package, with the desktop file
      # and icons, is defined in the NixOS configuration (docs/features/app-identity.md)
      build = pkgs.rustPlatform.buildRustPackage {
        pname = manifest.name;
        inherit (manifest) version;
        src = rustSrc;
        cargoLock.lockFile = ./Cargo.lock;
        nativeBuildInputs = [ pkgs.pkg-config ];
        buildInputs = libraries;
        # The text annotation tests lay out real glyphs
        FONTCONFIG_FILE = pkgs.makeFontsConf { fontDirectories = [ pkgs.dejavu_fonts ]; };
      };
    in
    {
      devShells.${system}.default = pkgs.mkShell {
        nativeBuildInputs = with pkgs; [
          pkg-config
          rustc
          cargo
          clippy
          rustfmt
          dbus # dbus-run-session
          docAtoms
        ];

        buildInputs = libraries;
      };

      # `nix flake check` runs what CI runs (.github/workflows/ci.yml)
      checks.${system} = {
        inherit build;

        clippy = build.overrideAttrs (old: {
          name = "${manifest.name}-clippy";
          nativeBuildInputs = old.nativeBuildInputs ++ [ pkgs.clippy ];
          buildPhase = "cargo clippy --offline --all-targets -- --deny warnings";
          doCheck = false;
          installPhase = "touch $out";
        });

        fmt = pkgs.runCommand "${manifest.name}-fmt" { nativeBuildInputs = [ pkgs.rustfmt ]; } ''
          rustfmt --check --edition ${manifest.edition} ${rustSrc}/src/main.rs
          touch $out
        '';

        docs = pkgs.runCommand "${manifest.name}-docs" { nativeBuildInputs = [ docAtoms ]; } ''
          cd ${./.}
          doc-atoms check
          touch $out
        '';
      };
    };
}
