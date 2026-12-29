{
  lib,
  rustPlatform,
  qt6,
  libGL,
}:

let
  modules = with qt6; [
    qtdeclarative
    qtpositioning
    qtsvg
    qtwayland
    qtwebchannel
    qtwebengine
  ];
in
rustPlatform.buildRustPackage {
  pname = "synclens-rs";
  version = (lib.importTOML ../rust/Cargo.toml).workspace.package.version;

  # The whole repository's relevant parts: the core crate compiles in the
  # themes the C++ app also uses.
  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../LICENSE
      ../resources
      (lib.fileset.difference ../rust (lib.fileset.maybeMissing ../rust/target))
    ];
  };

  cargoRoot = "rust";
  buildAndTestSubdir = "rust";
  cargoLock.lockFile = ../rust/Cargo.lock;

  nativeBuildInputs = [ qt6.wrapQtAppsHook ];
  buildInputs = [
    qt6.qtbase
    libGL
  ]
  ++ modules;

  # One prefix with every module, since CXX-Qt asks qmake where Qt is. Set
  # here because qtbase's setup hook points QMAKE at qtbase alone.
  preBuild = ''
    export QMAKE=${qt6.env "synclens-qt" modules}/bin/qmake
  '';

  postInstall = ''
    # The C++ package has a synclensctl too, until the port replaces it.
    mv $out/bin/synclensctl $out/bin/synclensctl-rs
    install -Dm644 resources/synclens-rs.desktop -t $out/share/applications
    install -Dm644 resources/icons/synclens.svg -t $out/share/icons/hicolor/scalable/apps
    install -Dm644 resources/icons/synclens-tray-*.svg -t $out/share/icons/hicolor/scalable/status
  '';

  meta = {
    description = "Unofficial Qt desktop wrapper for the Resilio Sync WebUI (Rust port)";
    homepage = "https://github.com/uairhahs/SyncLens";
    license = lib.licenses.mit;
    platforms = lib.platforms.linux;
    mainProgram = "synclens-rs";
  };
}
