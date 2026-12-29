//! The Qt calls that CXX-Qt has no binding for.

#[cxx_qt::bridge]
mod ffi {
    #[namespace = "QtWebEngineQuick"]
    unsafe extern "C++" {
        include!(<QtWebEngineQuick/qtwebenginequickglobal.h>);
        /// Must run before the application object is created.
        fn initialize();
    }

    unsafe extern "C++" {
        include!("synclens-rs/src/qt.h");
        /// Sets the window icon, and keeps the app running in the tray when
        /// its last window closes. Needs the application object.
        #[rust_name = "prepare_application"]
        fn prepareApplication();
    }
}

pub use ffi::{initialize, prepare_application};
