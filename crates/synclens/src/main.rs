//! The window layer of SyncLens. Anything that needs no Qt belongs in
//! `synclens-core`.

mod backend;
mod qt;
mod tray;

use std::env;
use std::sync::OnceLock;

use cxx_qt_lib::{QGuiApplication, QQmlApplicationEngine, QQuickStyle, QString, QUrl};
use synclens_core::request::{self, Command, FileRequest};
use synclens_core::single::{self, Claim};

/// Names what belongs to the running app: its socket, the autostart entry,
/// the tray item and the desktop file.
pub const ID: &str = "synclens";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What `main` hands to the backend, which QML creates.
pub struct Launch {
    pub claim: Option<Claim>,
    pub request: Option<FileRequest>,
}

pub static LAUNCH: OnceLock<Launch> = OnceLock::new();

/// `None` when a running copy took over.
fn claim(request: Option<&FileRequest>) -> Option<Option<Claim>> {
    let claim = single::runtime_dir().and_then(|dir| {
        let claim = single::claim(&dir, ID)?;
        if claim.is_none() {
            single::hand_over(&dir, ID, request)?;
        }
        Ok(claim)
    });
    match claim {
        Ok(Some(claim)) => Some(Some(claim)),
        Ok(None) => None,
        Err(e) => {
            eprintln!("SyncLens: cannot tell whether another copy is running: {e}");
            Some(None)
        }
    }
}

fn main() {
    let request = match request::parse(env::args_os().skip(1)) {
        Command::Help => {
            print!("{}", request::help(ID));
            return;
        }
        Command::Version => {
            println!("SyncLens {VERSION}");
            return;
        }
        Command::Run(request) => request,
    };
    let Some(claim) = claim(request.as_ref()) else {
        return;
    };
    let _ = LAUNCH.set(Launch { claim, request });

    // Qt WebEngine (Chromium) crashes where GBM or Vulkan are unavailable,
    // which is common on X11, so render in software unless told otherwise.
    if env::var_os("QTWEBENGINE_CHROMIUM_FLAGS").is_none() {
        // SAFETY: no other thread exists yet.
        unsafe { env::set_var("QTWEBENGINE_CHROMIUM_FLAGS", "--disable-gpu") };
    }
    // Lets Main.qml read Qt's own channel script from the resources; without
    // it QML may read no local file at all. Only our QML runs in the engine.
    // SAFETY: as above.
    unsafe { env::set_var("QML_XHR_ALLOW_FILE_READ", "1") };
    qt::initialize();

    let mut app = QGuiApplication::new();
    if let Some(mut app) = app.as_mut() {
        // Together they name the folder of the browser profiles,
        // ~/.local/share/SyncLens/SyncLens.
        app.as_mut()
            .set_organization_name(&QString::from("SyncLens"));
        app.as_mut()
            .set_application_name(&QString::from("SyncLens"));
        app.set_application_version(&QString::from(VERSION));
    }
    QGuiApplication::set_desktop_file_name(&QString::from(ID));
    qt::prepare_application();
    if env::var_os("QT_QUICK_CONTROLS_STYLE").is_none() {
        // Follows the desktop's palette and ships with Qt itself.
        QQuickStyle::set_style(&QString::from("Fusion"));
    }

    let mut engine = QQmlApplicationEngine::new();
    if let Some(engine) = engine.as_mut() {
        engine.load(&QUrl::from("qrc:/qt/qml/io/synclens/app/qml/Main.qml"));
    }
    let code = app.as_mut().map_or(1, |app| app.exec());
    // Before the application object goes: the pages and their profiles live
    // here.
    drop(engine);
    drop(app);
    std::process::exit(code);
}
