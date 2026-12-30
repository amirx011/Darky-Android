//! Native GPU terminal renderer for Darky, built on wgpu + glyphon.

#![forbid(unsafe_code)]

pub mod display;
pub mod fonts;
pub mod procedural;
pub mod renderer;
pub mod scene;
pub mod shaders;
pub mod theme;

pub use display::{
    clamp_display_zoom, display_fit_scale, display_geometry, DisplayGeometry, DisplayViewport,
};
pub use procedural::{procedural_glyph, undercurl_pattern, ProceduralGlyph, ProceduralKind};
pub use renderer::{configure_surface, Renderer, DISPLAY_IMAGE_ID};
pub use scene::{FontFamily, ImageDraw, Quad, Scene, ShapeTag, TextItem, TextSpan};
pub use theme::{hex_to_rgb, presets, rgba, Config, LookDef, PresetFile, ThemeDef};
