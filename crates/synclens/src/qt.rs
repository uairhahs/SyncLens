//! The Qt calls that CXX-Qt has no binding for.

use cxx_qt_lib::QString;

#[cxx_qt::bridge]
mod ffi {
    #[namespace = "QtWebEngineQuick"]
    unsafe extern "C++" {
        include!(<QtWebEngineQuick/qtwebenginequickglobal.h>);
        /// Must run before the application object is created.
        fn initialize();
    }

    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;

        include!(<QtGui/QIcon>);
        type QIcon;

        // Not CXX-Qt's type: Rust allows new functions only on a type of our own.
        include!(<QtGui/QGuiApplication>);
        type QGuiApplication;

        #[Self = "QGuiApplication"]
        #[rust_name = "set_quit_on_last_window_closed"]
        fn setQuitOnLastWindowClosed(quit: bool);

        #[Self = "QGuiApplication"]
        #[rust_name = "set_window_icon"]
        fn setWindowIcon(icon: &QIcon);
    }

    #[namespace = "rust::cxxqtlib1"]
    unsafe extern "C++" {
        include!("cxx-qt-lib/common.h");
        #[rust_name = "icon_from_file"]
        fn make_unique(file: &QString) -> UniquePtr<QIcon>;
    }
}

pub use ffi::initialize;

/// Sets the window icon, and keeps the app running in the tray when its last
/// window closes. Needs the application object.
pub fn prepare_application() {
    ffi::QGuiApplication::set_quit_on_last_window_closed(false);
    let icon = ffi::icon_from_file(&QString::from(":/icons/synclens.svg"));
    if let Some(icon) = icon.as_ref() {
        ffi::QGuiApplication::set_window_icon(icon);
    }
}
