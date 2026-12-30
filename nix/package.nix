{
  lib,
  rustPlatform,
  qt6,
  aws-lc,
  libGL,
  llvmPackages,
  pkg-config,
  zstd,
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

  common = {
    version = (lib.importTOML ../Cargo.toml).workspace.package.version;
    cargoLock.lockFile = ../Cargo.lock;
    nativeBuildInputs = [
      pkg-config
      qt6.wrapQtAppsHook
      # The wrapped lld: without it CXX-Qt falls back to gold, which is deprecated.
      llvmPackages.bintools
      zstd
    ];
    buildInputs = [
      qt6.qtbase
      # Newer nixpkgs builds aws-lc-sys against the system library.
      aws-lc
      libGL
    ]
    ++ modules;
    env.RUSTFLAGS = "-C link-arg=-fuse-ld=lld";
  };

  # One prefix with every module, since CXX-Qt asks qmake where Qt is. Set in
  # preBuild because qtbase's setup hook points QMAKE at qtbase alone.
  setQmake = ''
    export QMAKE=${qt6.env "synclens-qt" modules}/bin/qmake
  '';

  # The compiled dependencies, which take most of the build: CXX-Qt's C++
  # above all. On their own so that a change to our code does not rebuild
  # them, and so that CI can cache them.
  deps = rustPlatform.buildRustPackage (
    common
    // {
      pname = "synclens-deps";
      src = lib.fileset.toSource {
        root = ../.;
        fileset = lib.fileset.unions [
          ../Cargo.lock
          ../Cargo.toml
          (lib.fileset.fileFilter (file: file.name == "Cargo.toml") ../crates)
        ];
      };
      # Empty crates in place of ours.
      postPatch = ''
        mkdir crates/{synclens,synclens-core,synclensctl}/src
        touch crates/synclens-core/src/lib.rs
        echo 'fn main() {}' | tee crates/synclens/src/main.rs >crates/synclensctl/src/main.rs
      '';
      preBuild = setQmake;
      doCheck = false;
      dontFixup = true;
      # An archive keeps the file times, which Cargo compares.
      installPhase = ''
        tar -c target | zstd -T0 -o $out
      '';
    }
  );
in
rustPlatform.buildRustPackage (common // {
  pname = "synclens";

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

  # Our sources have to be newer than the empty crates in the archive.
  preBuild = setQmake + ''
    tar -xf ${deps} --zstd
    find crates -type f -exec touch {} +
    # The vendored ones are the same as in deps, but were copied just now.
    find ../cargo-vendor-dir -exec touch -h -d @1 {} +
  '';

  passthru = { inherit deps; };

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
})
