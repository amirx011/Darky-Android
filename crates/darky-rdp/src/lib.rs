//! Pure-Rust RDP client engine for Darky, built on IronRDP.
//!
//! The crate owns the network/session thread, TOFU certificate verification,
//! clipboard policy enforcement, decoded RGBA framebuffer and dirty-rectangle
//! tracking. It contains no `unsafe` code.

#![forbid(unsafe_code)]

pub mod clipboard;
pub mod credentials;
pub mod framebuffer;
pub mod network;
pub mod scancodes;
pub mod session;
pub mod tofu;
