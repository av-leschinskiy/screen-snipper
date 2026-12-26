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

      # The rest of the GTK stack comes with these two
      libraries = [
        pkgs.gtk4
        pkgs.libadwaita
      ];

      docAtoms = pkgs.callPackage ./vendor/doc-atoms { };

      # The installed application (docs/features/app-identity.md)
      package = pkgs.rustPlatform.buildRustPackage {
        pname = manifest.name;
        inherit (manifest) version;
        src = lib.fileset.toSource {
          root = ./.;
          fileset = lib.fileset.unions [
            ./Cargo.toml
            ./Cargo.lock
            ./src
            ./help # embedded in the binary
            ./data
          ];
        };
        cargoLock.lockFile = ./Cargo.lock;
        nativeBuildInputs = [
          pkgs.pkg-config
          # GTK aborts the application when the color dialog cannot find its GSettings
          # schemas, and programs started with a GNOME shortcut do not inherit them
          pkgs.wrapGAppsHook4
        ];
        buildInputs = libraries;
        # The text annotation tests lay out real glyphs
        FONTCONFIG_FILE = pkgs.makeFontsConf { fontDirectories = [ pkgs.dejavu_fonts ]; };

        postInstall = ''
          install -Dm644 -t $out/share/applications data/*.desktop
          cp -r data/icons $out/share/
        '';

        # GNOME and the code find the files of data/ by name
        doInstallCheck = true;
        nativeInstallCheckInputs = [ pkgs.desktop-file-utils ];
        installCheckPhase = ''
          runHook preInstallCheck
          check() { "$@" || { echo "install check failed: $*"; exit 1; }; }

          id=$(sed -n 's/^const APP_ID: &str = "\(.*\)";$/\1/p' src/main.rs)
          desktop=$out/share/applications/$id.desktop
          icons=$out/share/icons/hicolor

          check desktop-file-validate "$desktop"
          check grep -qx "Icon=$id" "$desktop"
          check grep -qx "Exec=${manifest.name}" "$desktop"
          for size in "$icons"/*x*; do
            check test -f "$size/apps/$id.png"
          done
          for icon in $(grep -rhoE '${manifest.name}-[a-z-]+-symbolic' src | sort -u); do
            check test -f "$icons/scalable/actions/$icon.svg"
          done
          check grep -q gsettings-schemas/gtk4 "$out/bin/${manifest.name}"
          runHook postInstallCheck
        '';
      };
    in
    {
      packages.${system}.default = package;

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
        inherit package;

        clippy = package.overrideAttrs (old: {
          name = "${manifest.name}-clippy";
          nativeBuildInputs = old.nativeBuildInputs ++ [ pkgs.clippy ];
          buildPhase = "cargo clippy --offline --all-targets -- --deny warnings";
          doCheck = false;
          installPhase = "touch $out";
          doInstallCheck = false;
        });

        fmt = pkgs.runCommand "${manifest.name}-fmt" { nativeBuildInputs = [ pkgs.rustfmt ]; } ''
          rustfmt --check --edition ${manifest.edition} ${./src}/main.rs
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
