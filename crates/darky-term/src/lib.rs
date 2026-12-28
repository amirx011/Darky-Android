//! Native terminal emulation core used by the Darky GPU renderer.
//!
//! This crate contains no windowing or GPU dependencies so it can be tested
//! headlessly and reused by the native app and CLI tools.

#![forbid(unsafe_code)]

pub mod color;
pub mod grid;
pub mod kitty_graphics;
pub mod parser;
pub mod placeholder;
pub mod sixel;
pub mod terminal;

pub use color::{Attrs, Cell, Color, Pen, Rgb, TextScaleMeta, UnderlineStyle};
pub use grid::{Charset, Line, LineSize, SavedCursor, Screen, Scrollback};
pub use kitty_graphics::{AnimState, AnimationFrame, Image, KittyGraphics, Placement};
pub use parser::Parser;
pub use placeholder::{
    decode_placeholder_cell, decode_placeholder_cell_in_run, PlaceholderCell, PlaceholderInfo,
};
pub use sixel::{decode_sixel, SixelImage};
pub use terminal::{
    ClipboardRequest, CursorShape, KeyEventType, KeyInput, MimeClipboardRequest, MouseEncoding,
    MouseMode, Notification, NotificationAction, NotificationEvent, NotificationOccasion,
    PointerShape, ShellMark, Terminal, TerminalEvent, WindowOp,
};
