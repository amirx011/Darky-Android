    use super::*;

    #[test]
    fn display_region_range_computes_strided_sub_rectangles() {
        // 8x4 RGBA frame (stride 32 bytes).
        assert_eq!(
            display_region_range(8, 4, DamageRect::full(8, 4)),
            Some((0, 8 * 4 * 4))
        );
        assert_eq!(
            display_region_range(8, 4, DamageRect::new(2, 1, 3, 2)),
            Some((32 + 8, 32 + 32 + 20))
        );
        assert_eq!(display_region_range(8, 4, DamageRect::new(8, 0, 4, 4)), None);
        assert_eq!(display_region_range(8, 4, DamageRect::new(0, 4, 4, 1)), None);
        assert_eq!(display_region_range(8, 4, DamageRect::new(0, 0, 0, 1)), None);
        assert_eq!(display_region_range(0, 4, DamageRect::full(0, 4)), None);
        // Saturating damage coordinates must never wrap into a valid range.
        assert_eq!(
            display_region_range(8, 4, DamageRect::new(u32::MAX, u32::MAX, 1, 1)),
            None
        );
    }

    #[test]
    fn display_image_id_does_not_collide_with_kitty_range() {
        assert_eq!(DISPLAY_IMAGE_ID, u64::MAX - 1);
        assert_ne!(DISPLAY_IMAGE_ID, 0);
    }

    #[test]
    fn text_metrics_snap_to_physical_pixels() {
        assert_eq!(snap_px(13.2), 13.0);
        assert_eq!(snap_px(13.6), 14.0);
        assert_eq!(snap_px(0.1), 1.0);
        assert_eq!(snap_px(f32::NAN), 1.0);
        assert_eq!(snap_coord(14.4), 14.0);
        assert_eq!(snap_coord(14.6), 15.0);
        assert_eq!(snap_coord(f32::NAN), 0.0);
    }

    #[test]
    fn ui_font_candidates_are_ordered_by_preference() {
        assert_eq!(UI_FONT_CANDIDATES[0], "Inter");
        assert!(UI_FONT_CANDIDATES.contains(&"Adwaita Sans"));
        assert!(UI_FONT_CANDIDATES.contains(&"Noto Sans"));
    }

    #[test]
    fn globals_uniform_matches_shader_layout() {
        let globals = globals_uniform(980, 620, 12.0, false);
        assert_eq!(globals, [980.0, 620.0, 12.0, 0.0]);
        assert!(globals[2] > 0.0);
        assert_eq!(globals_uniform(980, 620, 12.0, true)[3], 1.0);
        assert_eq!(std::mem::size_of::<[f32; 4]>(), 16);
    }

    #[test]
    fn rotated_quads_keep_rotation_and_skip_pixel_snap() {
        let angle = std::f32::consts::FRAC_PI_4;
        let quad = Quad::rect(1.2, 2.3, 10.0, 1.5, [1.0; 4])
            .rounded(0.75)
            .rotated(angle);
        let instance = quad_instance(quad).expect("visible quad");
        assert_eq!(instance.pos, [1.2, 2.3]);
        assert_eq!(instance.size, [10.0, 1.5]);
        assert_eq!(instance.params[2], angle);
    }

    #[test]
    fn zero_size_quads_are_skipped() {
        let mut quad = Quad::rect(2.0, 3.0, 0.0, 4.0, [1.0; 4]);
        assert!(quad_instance(quad).is_none());
        quad.w = 4.0;
        quad.h = 0.0;
        assert!(quad_instance(quad).is_none());
        quad.w = -1.0;
        assert!(quad_instance(quad).is_none());
        quad.w = 4.0;
        quad.h = 4.0;
        assert!(quad_instance(quad).is_some());
        // Non-finite extents must never reach the GPU instance buffer.
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            quad.w = bad;
            quad.h = 4.0;
            assert!(quad_instance(quad).is_none(), "width {bad} must be skipped");
            quad.w = 4.0;
            quad.h = bad;
            assert!(
                quad_instance(quad).is_none(),
                "height {bad} must be skipped"
            );
        }
    }

    #[test]
    fn procedural_quad_passes_kind_and_pattern() {
        use crate::procedural::ProceduralKind;
        assert_eq!(std::mem::size_of::<QuadInstance>(), 96);
        let quad = Quad::rect(0.0, 0.0, 8.0, 16.0, [1.0; 4]).procedural(
            ProceduralKind::BoxDrawing,
            [0x055 as f32, 1.5, 0x253C as f32, 0.0],
        );
        let instance = quad_instance(quad).expect("visible quad");
        assert_eq!(instance.params[3], 1.0);
        assert_eq!(instance.pattern, [0x055 as f32, 1.5, 0x253C as f32, 0.0]);
        let curl = Quad::rect(0.0, 0.0, 8.0, 4.0, [1.0; 4])
            .procedural(ProceduralKind::Undercurl, [1.2, 1.0, 1.0, 0.0]);
        assert_eq!(quad_instance(curl).expect("curl").params[3], 5.0);
    }

    #[test]
    fn shaped_key_hash_and_match_track_every_shaping_input() {
        use crate::scene::{TextItem, TextSpan};
        let mut item = TextItem::single(
            0.0,
            0.0,
            14.0,
            [0.9, 0.9, 0.9, 1.0],
            FontFamily::Mono,
            "hello",
        );
        let h1 = shaped_key_hash(&item, "JetBrains Mono", 14.0, 19.0, None);
        let h2 = shaped_key_hash(&item, "JetBrains Mono", 14.0, 19.0, None);
        assert_eq!(h1, h2);
        let key = ShapedKey {
            family: "JetBrains Mono".to_string(),
            font_size_bits: 14.0f32.to_bits(),
            line_height_bits: 19.0f32.to_bits(),
            width_bits: None,
            spans: item
                .spans
                .iter()
                .map(|span| ShapedSpan {
                    text: span.text.clone(),
                    color_bits: span.color.map(f32::to_bits),
                    bold: span.bold,
                    italic: span.italic,
                })
                .collect(),
        };
        assert!(shaped_key_matches(
            &key,
            &item,
            "JetBrains Mono",
            14.0,
            19.0,
            None
        ));
        item.spans.push(TextSpan::new("!", [1.0, 0.0, 0.0, 1.0]));
        assert_ne!(
            h1,
            shaped_key_hash(&item, "JetBrains Mono", 14.0, 19.0, None)
        );
        assert!(!shaped_key_matches(
            &key,
            &item,
            "JetBrains Mono",
            14.0,
            19.0,
            None
        ));
        assert_ne!(
            h1,
            shaped_key_hash(&item, "JetBrains Mono", 14.0, 19.0, Some(120.0))
        );
    }

    #[test]
    fn tagged_shaped_entries_omit_full_key() {
        use crate::scene::{TextItem, TextSpan};
        let mut font_system = create_font_system();
        let mut shaped: HashMap<ShapeCacheKey, Vec<ShapedEntry>> = HashMap::new();
        let tag = ShapeTag {
            slot: 1,
            line_generation: 2,
            style_generation: 3,
            index: 0,
        };
        let mut tagged = TextItem::single(
            0.0,
            0.0,
            14.0,
            [0.9, 0.9, 0.9, 1.0],
            FontFamily::Mono,
            "tagged",
        );
        tagged.shape_tag = Some(tag);
        tagged.spans.push(TextSpan::new("!", [1.0, 0.0, 0.0, 1.0]));
        let plain = TextItem::single(
            0.0,
            0.0,
            14.0,
            [0.9, 0.9, 0.9, 1.0],
            FontFamily::Mono,
            "plain",
        );
        let items = [tagged, plain];
        let handles = shape_items(
            &mut font_system,
            &mut shaped,
            1,
            &items,
            "monospace",
            "sans-serif",
            false,
            false,
        );
        assert_eq!(handles.len(), 2);
        let tagged_entry = &shaped[&ShapeCacheKey::Tag(tag)][0];
        assert!(tagged_entry.key.is_none());
        let plain_entry = &shaped[&handles[1].0][handles[1].1];
        assert!(plain_entry.key.is_some());
    }

    #[test]
    fn shape_cache_tag_keys_distinguish_row_style_and_run() {
        use std::collections::HashSet;
        let base = ShapeTag {
            slot: 7,
            line_generation: 11,
            style_generation: 13,
            index: 17,
        };
        let keys = [
            ShapeCacheKey::Tag(base),
            ShapeCacheKey::Tag(ShapeTag { slot: 8, ..base }),
            ShapeCacheKey::Tag(ShapeTag {
                line_generation: 12,
                ..base
            }),
            ShapeCacheKey::Tag(ShapeTag {
                style_generation: 14,
                ..base
            }),
            ShapeCacheKey::Tag(ShapeTag { index: 18, ..base }),
            ShapeCacheKey::Text(base.index as u64),
        ];
        let unique: HashSet<ShapeCacheKey> = keys.iter().copied().collect();
        assert_eq!(unique.len(), keys.len());
        assert_ne!(
            ShapeCacheKey::Tag(base),
            ShapeCacheKey::Tag(ShapeTag { index: 18, ..base })
        );
        assert_eq!(
            ShapeCacheKey::Tag(base),
            ShapeCacheKey::Tag(ShapeTag { ..base })
        );
    }

    #[test]
    fn opaque_surfaces_render_directly_for_supported_srgb_formats() {
        assert!(can_render_direct(false, OFFSCREEN_FORMAT));
        assert!(can_render_direct(false, TextureFormat::Bgra8UnormSrgb));
        assert!(!can_render_direct(true, OFFSCREEN_FORMAT));
        assert!(!can_render_direct(true, TextureFormat::Bgra8UnormSrgb));
        assert!(!can_render_direct(false, TextureFormat::Rgba8Unorm));
        assert!(!can_render_direct(false, TextureFormat::Bgra8Unorm));
    }

    #[test]
    fn scene_pipelines_follow_direct_surface_format() {
        assert_eq!(
            scene_target_format(TextureFormat::Bgra8UnormSrgb),
            TextureFormat::Bgra8UnormSrgb
        );
        assert_eq!(scene_target_format(OFFSCREEN_FORMAT), OFFSCREEN_FORMAT);
        assert_eq!(
            scene_target_format(TextureFormat::Rgba8Unorm),
            OFFSCREEN_FORMAT
        );
    }

    #[test]
    fn transparent_bgra_surfaces_composite_through_an_offscreen_bgra_target() {
        // Desktop compositors may request alpha even on Bgra8UnormSrgb.
        // The frame must then stay off the direct path, but the offscreen
        // texture shares the surface format so the composite pipeline can
        // sample and write without a mismatch.
        let format = TextureFormat::Bgra8UnormSrgb;
        assert!(!can_render_direct(true, format));
        assert_eq!(scene_target_format(format), format);
        assert!(format.has_srgb_suffix());
        // Non-sRGB transparent targets still use the sRGB offscreen texture
        // and manual encoding in the composite shader.
        let linear = TextureFormat::Rgba8Unorm;
        assert!(!can_render_direct(true, linear));
        assert_eq!(scene_target_format(linear), OFFSCREEN_FORMAT);
        assert!(!linear.has_srgb_suffix());
    }

    #[test]
    fn surface_format_prefers_offscreen_format_for_direct_rendering() {
        let formats = [
            TextureFormat::Bgra8UnormSrgb,
            TextureFormat::Rgba8UnormSrgb,
            TextureFormat::Rgba8Unorm,
        ];
        assert_eq!(choose_surface_format(&formats), OFFSCREEN_FORMAT);
        assert_eq!(
            choose_surface_format(&[TextureFormat::Bgra8UnormSrgb, TextureFormat::Rgba8Unorm]),
            TextureFormat::Bgra8UnormSrgb
        );
    }

    #[test]
    fn kawase_blur_levels_scale_and_respect_screen_size() {
        assert_eq!(kawase_levels(0.0, 1920, 1080), 0);
        assert_eq!(kawase_levels(f32::NAN, 1920, 1080), 0);
        assert_eq!(kawase_levels(0.01, 1920, 1080), 1);
        assert_eq!(kawase_levels(0.5, 1920, 1080), 3);
        assert_eq!(kawase_levels(1.0, 1920, 1080), 6);
        assert_eq!(kawase_levels(1.0, 2, 2), 1);
        assert_eq!(kawase_levels(1.0, 1, 1), 0);
        assert_eq!(blur_level_size(1920, 1080, 0), (960, 540));
        assert_eq!(blur_level_size(1920, 1080, 5), (30, 16));
        assert_eq!(blur_level_size(2, 2, 0), (1, 1));
    }

    #[test]
    fn display_upload_plan_forces_full_upload_when_source_switches() {
        use DisplayUploadPlan::{Damage, Full, Recreate, Skip};
        // No existing surface / size change allocates a fresh texture.
        assert_eq!(display_upload_plan(None, 800, 600, 1, 7), Recreate);
        assert_eq!(display_upload_plan(Some((800, 600, 1, 7)), 640, 480, 1, 7), Recreate);
        // Same source and generation reuses the current texture.
        assert_eq!(display_upload_plan(Some((800, 600, 1, 7)), 800, 600, 1, 7), Skip);
        // A newer generation from the same source only needs damage updates.
        assert_eq!(display_upload_plan(Some((800, 600, 1, 7)), 800, 600, 1, 8), Damage);
        // Switching tabs can land on another source with the same size and
        // generation number; that must repaint the whole frame, never skip.
        assert_eq!(display_upload_plan(Some((800, 600, 1, 7)), 800, 600, 2, 7), Full);
        assert_eq!(display_upload_plan(Some((800, 600, 0, 0)), 800, 600, 1, 0), Full);
    }

    #[test]
    fn blur_level_sizes_are_clamped_to_device_texture_limit() {
        // A window wider than the GPU texture limit must not create a level-0
        // blur target beyond max_texture_dimension_2d.
        assert_eq!(clamped_blur_level_size(10_000, 5_000, 0, 4096), (4096, 2500));
        assert_eq!(clamped_blur_level_size(10_000, 5_000, 1, 4096), (2500, 1250));
        assert_eq!(clamped_blur_level_size(1920, 1080, 0, 4096), (960, 540));
        // Degenerate limits still clamp to a valid 1x1 texture.
        assert_eq!(clamped_blur_level_size(64, 64, 0, 0), (1, 1));
        assert_eq!(clamped_blur_level_size(2, 2, 0, 4096), (1, 1));
    }
