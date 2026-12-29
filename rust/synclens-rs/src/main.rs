//! The window layer of SyncLens. Anything that needs no Qt belongs in
//! `synclens-core`.

mod backend;
mod icon;
mod tray;
mod webengine;

use std::env;

use cxx_qt_lib::{QGuiApplication, QQmlApplicationEngine, QQuickStyle, QString, QUrl};

fn main() {
    // Qt WebEngine (Chromium) crashes where GBM or Vulkan are unavailable,
    // which is common on X11, so render in software unless told otherwise.
    if env::var_os("QTWEBENGINE_CHROMIUM_FLAGS").is_none() {
        // SAFETY: no other thread exists yet.
        unsafe { env::set_var("QTWEBENGINE_CHROMIUM_FLAGS", "--disable-gpu") };
    }
    webengine::initialize();

    let mut app = QGuiApplication::new();
    if let Some(mut app) = app.as_mut() {
        // Also names the browser profile's folder, ~/.local/share/synclens-rs:
        // the C++ app's is never touched.
        app.as_mut()
            .set_application_name(&QString::from("synclens-rs"));
        app.set_application_version(&QString::from(env!("CARGO_PKG_VERSION")));
    }
    QGuiApplication::set_desktop_file_name(&QString::from("synclens-rs"));
    icon::set_window_icon();
    if env::var_os("QT_QUICK_CONTROLS_STYLE").is_none() {
        // Follows the desktop's palette and ships with Qt itself.
        QQuickStyle::set_style(&QString::from("Fusion"));
    }

    let mut engine = QQmlApplicationEngine::new();
    if let Some(engine) = engine.as_mut() {
        engine.load(&QUrl::from("qrc:/qt/qml/io/synclens/app/qml/Main.qml"));
    }
    let code = app.as_mut().map_or(1, |app| app.exec());
    // Before the application object goes: the page and its profile live here.
    drop(engine);
    drop(app);
    std::process::exit(code);
}
