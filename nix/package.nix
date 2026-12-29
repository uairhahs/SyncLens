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
  pname = "synclens";
  version = (lib.importTOML ../Cargo.toml).workspace.package.version;

  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../Cargo.lock
      ../Cargo.toml
      ../LICENSE
      ../crates
      ../resources
      ../scripts/install-files.sh
    ];
  };

  cargoLock.lockFile = ../Cargo.lock;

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
    BIN_DIR= bash scripts/install-files.sh $out
  '';

  meta = {
    description = "Unofficial Qt desktop wrapper for the Resilio Sync WebUI";
    homepage = "https://github.com/uairhahs/SyncLens";
    license = lib.licenses.mit;
    platforms = lib.platforms.linux;
    mainProgram = "synclens";
  };
}
