#[cfg(windows)]
#[path = "window_win.rs"]
mod imp;

#[cfg(not(windows))]
#[path = "window_unix.rs"]
mod imp;

pub use imp::run_app;
