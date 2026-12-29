//! Qt WebEngine's start-up call, which CXX-Qt has no binding for.

#[cxx_qt::bridge]
mod ffi {
    #[namespace = "QtWebEngineQuick"]
    unsafe extern "C++" {
        include!(<QtWebEngineQuick/qtwebenginequickglobal.h>);
        /// Must run before the application object is created.
        fn initialize();
    }
}

pub use ffi::initialize;
