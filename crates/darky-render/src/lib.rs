//! Native GPU terminal renderer for Darky, built on wgpu + glyphon.

#![forbid(unsafe_code)]

pub mod fonts;
pub mod procedural;
pub mod renderer;
pub mod scene;
pub mod shaders;
pub mod theme;

pub use procedural::{procedural_glyph, undercurl_pattern, ProceduralGlyph, ProceduralKind};
pub use renderer::{configure_surface, Renderer};
pub use scene::{FontFamily, ImageDraw, Quad, Scene, ShapeTag, TextItem, TextSpan};
pub use theme::{hex_to_rgb, presets, rgba, Config, LookDef, PresetFile, ThemeDef};
