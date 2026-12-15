#![deny(unsafe_code)]

pub mod assets;
#[cfg(windows)]
pub mod backdrop;
#[cfg(not(windows))]
#[path = "backdrop_stub.rs"]
pub mod backdrop;
pub mod ipc;
#[cfg(windows)]
pub mod shell_integration;
#[cfg(not(windows))]
#[path = "shell_integration_stub.rs"]
pub mod shell_integration;
#[cfg(windows)]
pub mod tray;
pub mod updater;
pub mod window;
