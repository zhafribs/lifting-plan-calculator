{
  description = "Lifting Plan Calculator — plan a crane lift and check it against the load chart";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = {
    self,
    nixpkgs,
  }: let
    inherit (nixpkgs) lib;
    systems = ["x86_64-linux" "aarch64-linux"];

    version = (builtins.fromJSON (builtins.readFile ./src-tauri/tauri.conf.json)).version;

    mkPackage = pkgs:
      pkgs.rustPlatform.buildRustPackage {
        pname = "lifting-plan-calculator";
        inherit version;

        src = self;

        # importCargoLock beats cargoHash: a dependency bump changes the
        # lockfile alone, with no hash to regenerate by hand.
        cargoDeps = pkgs.rustPlatform.importCargoLock {
          lockFile = ./src-tauri/Cargo.lock;
        };
        buildAndTestSubdir = "src-tauri";
        # The cargo setup hook looks for Cargo.lock at the root unless told
        # the crate lives in a subdirectory.
        env.cargoRoot = "src-tauri";

        nativeBuildInputs = with pkgs; [pkg-config wrapGAppsHook3];
        buildInputs = with pkgs; [gtk3 webkitgtk_4_1 libsoup_3 librsvg openssl];

        postInstall = ''
          # The crate also emits cdylib/staticlib for Tauri mobile targets;
          # the desktop app needs neither.
          rm -rf $out/lib

          install -Dm644 packaging/lifting-plan-calculator.desktop \
            $out/share/applications/lifting-plan-calculator.desktop
          install -Dm644 src-tauri/icons/128x128.png \
            $out/share/icons/hicolor/128x128/apps/lifting-plan-calculator.png
          install -Dm644 LICENSE $out/share/licenses/lifting-plan-calculator/LICENSE
          install -Dm644 THIRD_PARTY_NOTICES.md \
            $out/share/licenses/lifting-plan-calculator/THIRD_PARTY_NOTICES.md
        '';

        meta = with lib; {
          description = "Crane lift planner that checks the load chart and prints the working";
          homepage = "https://github.com/zhafribs/lifting-plan-calculator";
          license = licenses.gpl3Plus;
          mainProgram = "lifting-plan-calculator";
          platforms = platforms.linux;
        };
      };
  in {
    packages = lib.genAttrs systems (system: let
      pkg = mkPackage nixpkgs.legacyPackages.${system};
    in {
      default = pkg;
      lifting-plan-calculator = pkg;
    });

    overlays.default = final: prev: {
      lifting-plan-calculator = mkPackage final;
    };

    devShells = lib.genAttrs systems (system: let
      pkgs = nixpkgs.legacyPackages.${system};
    in {
      default = pkgs.mkShell {
        inputsFrom = [self.packages.${system}.default];
        packages = with pkgs; [cargo rustc rustfmt clippy pkg-config];
      };
    });

    formatter = lib.genAttrs systems (system: nixpkgs.legacyPackages.${system}.alejandra);
  };
}
