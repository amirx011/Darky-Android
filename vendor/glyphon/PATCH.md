# Local glyphon patch

Darky vendors `glyphon` 0.12 under `vendor/glyphon` and redirects it with
`[patch.crates-io]` in the workspace `Cargo.toml`.

## Why

`glyphon 0.12`'s `src/shader.wgsl` marks its fragment position output with the
optional WGSL attribute `@invariant`. Naga 30 translates that to
`invariant gl_FragCoord;` in GLSL for OpenGL ES, which is not valid GLSL ES
syntax; the Android OpenGL backend fails shader compilation at runtime.
The source change removes that optional attribute (see the comment in
`vendor/glyphon/src/shader.wgsl`).

The manifest also raises the vendored crate's `lru` dependency floor to
`0.18.2`, which contains the fix for RUSTSEC-2026-0253 (use-after-free in
`LruCache::pop()`).

The vendored copy is kept on the same `wgpu` major version as the workspace
(currently `wgpu` 31). Upgrading to `wgpu` 31 required adding
`texture_binding_view_dimension: None` to the atlas `TextureDescriptor`
initializers; the shader edit above is unchanged.

## Scope and safety

- The shader patch touches only `src/shader.wgsl`; the two existing `unsafe` blocks in the vendored crate (`Viewport::update` and `TextRenderer::prepare`) are unchanged upstream code and are audited during security review.
- Removing `@invariant` affects only shader optimization/consistency hints;
  it does not change vertex layout, buffer sizes, or memory safety.
- `cargo deny check` and the workspace tests build against this path; the
  Python test `tests/python/test_vendor_patch.py` guards the patch contract
  and ensures `Cargo.toml` keeps the `[patch.crates-io]` entry.

## Updating

When upgrading `glyphon`, remove the patch if upstream has dropped
`@invariant` or naga no longer emits the invalid GLSL. Otherwise re-vendor the
new version, reapply the one-line shader edit, update this file and the test,
and re-run the OpenGL ES smoke check and the unsafe audit.
