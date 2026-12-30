    use super::*;

    fn key_event(
        physical: KeyCode,
        logical: &str,
        text: Option<&str>,
        state: ElementState,
    ) -> KeyEvent {
        KeyEvent {
            physical_key: PhysicalKey::Code(physical),
            logical_key: Key::Character(logical.into()),
            text: text.map(Into::into),
            text_with_all_modifiers: text.map(Into::into),
            key_without_modifiers: Key::Character(logical.into()),
            location: KeyLocation::Standard,
            state,
            repeat: false,
        }
    }

    #[test]
    fn hardware_meta_state_maps_to_winit_modifiers() {
        assert_eq!(
            hardware_meta_mods(0x1 | 0x2 | 0x1000 | 0x10000),
            ModifiersState::SHIFT
                | ModifiersState::ALT
                | ModifiersState::CONTROL
                | ModifiersState::META
        );
        assert_eq!(
            hardware_meta_mods(0x40 | 0x20 | 0x2000 | 0x20000),
            ModifiersState::SHIFT
                | ModifiersState::ALT
                | ModifiersState::CONTROL
                | ModifiersState::META
        );
        assert_eq!(hardware_meta_mods(0), ModifiersState::empty());
        assert_eq!(
            merge_hardware_mods(ModifiersState::SHIFT, 0x2000),
            ModifiersState::SHIFT | ModifiersState::CONTROL
        );
    }

    #[test]
    fn hardware_modifiers_drive_shortcuts_and_control_bytes() {
        let ctrl_a = key_event(KeyCode::KeyA, "a", Some("a"), ElementState::Pressed);
        let ctrl_shift_p = key_event(KeyCode::KeyP, "p", Some("p"), ElementState::Pressed);
        let shift_f3 = key_event(KeyCode::F3, "f3", None, ElementState::Pressed);

        let ctrl_mods = merge_hardware_mods(ModifiersState::empty(), 0x1000);
        assert_eq!(shortcut_name(&ctrl_a, ctrl_mods), "ctrl+a");
        let ctrl_shift_mods = merge_hardware_mods(ModifiersState::empty(), 0x1000 | 0x1);
        assert_eq!(
            shortcut_name(&ctrl_shift_p, ctrl_shift_mods),
            "ctrl+shift+p"
        );
        let shift_mods = merge_hardware_mods(ModifiersState::empty(), 0x80);
        assert_eq!(shortcut_name(&shift_f3, shift_mods), "shift+f3");

        let term = Terminal::new(10, 2, 10);
        let input = build_key_input(&ctrl_a, ctrl_mods, false);
        assert_eq!(term.encode_key(&input), vec![0x01]);

        let f3_input = build_key_input(&shift_f3, shift_mods, false);
        assert_eq!(f3_input.mods & KITTY_MOD_SHIFT, KITTY_MOD_SHIFT);
    }
