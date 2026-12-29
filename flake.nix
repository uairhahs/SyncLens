{
  description = "SyncLens: Qt desktop wrapper for the Resilio Sync WebUI";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { self, nixpkgs }:
    let
      forAllSystems = nixpkgs.lib.genAttrs [ "x86_64-linux" "aarch64-linux" ];
    in
    {
      packages = forAllSystems (system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
          synclens = pkgs.qt6Packages.callPackage ./nix/package.nix { };
        in
        {
          inherit synclens;
          # The Rust port, until it reaches parity and replaces the C++ app.
          synclens-rs = pkgs.callPackage ./nix/package-rs.nix { };
          default = synclens;
        });

      # Toolchain and Qt for the Rust port: nix develop, then cargo in rust/.
      devShells = forAllSystems (system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
          # One prefix with every module, since CXX-Qt asks qmake where Qt is.
          qt = pkgs.qt6.env "synclens-qt" (with pkgs.qt6; [
            qtdeclarative
            qtpositioning
            qtsvg
            qtwayland
            qtwebchannel
            qtwebengine
          ]);
        in
        {
          default = pkgs.mkShell {
            # Debug builds are unoptimised, which _FORTIFY_SOURCE warns about.
            hardeningDisable = [ "fortify" ];
            # The wrapped lld: CXX-Qt prefers lld, and Rust warns about gold.
            packages = with pkgs; [ cargo clippy rustc rustfmt qt llvmPackages.bintools ];
            buildInputs = [ pkgs.libGL ];
            RUSTFLAGS = "-C link-arg=-fuse-ld=lld";
            QMAKE = "${qt}/bin/qmake";
            QML2_IMPORT_PATH = "${qt}/lib/qt-6/qml";
            QT_PLUGIN_PATH = "${qt}/lib/qt-6/plugins";
          };
        });

      overlays.default = final: _prev: {
        synclens = final.qt6Packages.callPackage ./nix/package.nix { };
      };
    };
}
