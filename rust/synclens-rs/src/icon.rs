//! The window's icon.

#[cxx_qt::bridge]
mod ffi {
    unsafe extern "C++" {
        include!("synclens-rs/src/icon.h");
        /// Needs the application object.
        #[rust_name = "set_window_icon"]
        fn setWindowIcon();
    }
}

pub use ffi::set_window_icon;
