//! Embedded pure-Rust Wayland compositor for Darky's local Linux display.
//!
//! The crate provides a minimal in-process Wayland server speaking the core
//! protocol over a Unix socket, with `wl_shm` software buffers, `xdg-shell`
//! single-maximized/tiled toplevels, seat input injection and clipboard policy
//! bridging. `darky-app` consumes immutable [`DisplayFrame`] snapshots and
//! uploads damaged rectangles to a GPU texture.
//!
//! Unsafe code is confined to [`shm`] (the Unix shared-memory/`SCM_RIGHTS`
//! boundary) and a small poll/wake-pipe helper in [`server`]. Every `unsafe`
//! block is documented with a `// SAFETY:` comment and covered by
//! `tests/python/test_unsafe_audit.py`.

pub mod frame;
pub mod keymap;
pub mod server;
pub mod shm;
pub mod wire;

pub use frame::{DamageRect, DisplayFrame, FrameStore};
pub use server::{
    start as start_server, DisplayConfig, DisplayInput, DisplayServerHandle,
};
