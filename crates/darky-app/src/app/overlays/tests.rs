    use super::*;
use super::selection::*;

    #[test]
    fn selection_extras_cache_key_tracks_tab_selection_and_language() {
        let selection = Selection {
            anchor: (1, 0),
            head: (1, 4),
            mode: SelectionMode::Linear,
        };
        let base = selection_extras_cache_key(1, Some(selection), Lang::En);
        assert!(base.is_some());
        assert_ne!(
            base,
            selection_extras_cache_key(2, Some(selection), Lang::En)
        );
        assert_ne!(
            base,
            selection_extras_cache_key(1, Some(selection), Lang::Fa)
        );
        assert_ne!(
            base,
            selection_extras_cache_key(
                1,
                Some(Selection {
                    anchor: (1, 1),
                    head: (1, 4),
                    mode: SelectionMode::Linear,
                }),
                Lang::En
            )
        );
        assert_eq!(selection_extras_cache_key(1, None, Lang::En), None);
    }

    #[test]
    fn selection_extras_recompute_for_language_and_selection_changes() {
        let mut term = Terminal::new(40, 4, 100);
        term.feed(
            b"\x1b]133;A\x07$ \x1b]133;B\x07cmd\r\n\
              \x1b]133;C\x07https://example.com\r\n\x1b]133;D;0\x07",
        );
        let url_selection = Selection {
            anchor: (1, 0),
            head: (1, 18),
            mode: SelectionMode::Linear,
        };

        let en = selection_extras_for(&term, Some(url_selection), Lang::En);
        let en_url = messages(Lang::En).open_url;
        let en_output = messages(Lang::En).select_output;
        assert!(en.iter().any(|(label, action)| {
            label == en_url
                && matches!(action, HitAction::SelectionOpenUrl(url) if url == "https://example.com")
        }));
        assert!(en.iter().any(|(label, _)| label == en_output));

        // Switching UI language changes the labels but keeps the actions.
        let fa = selection_extras_for(&term, Some(url_selection), Lang::Fa);
        let fa_labels: Vec<&str> = fa.iter().map(|(label, _)| label.as_str()).collect();
        assert!(fa_labels.contains(&messages(Lang::Fa).open_url));
        assert!(fa_labels.contains(&messages(Lang::Fa).select_output));
        assert!(!fa_labels.contains(&en_url));

        // Moving the selection off the URL clears the URL action; selecting
        // the trailing prompt row avoids the "select output" action too.
        let plain = Selection {
            anchor: (2, 0),
            head: (2, 0),
            mode: SelectionMode::Linear,
        };
        let extras = selection_extras_for(&term, Some(plain), Lang::En);
        assert!(
            !extras
                .iter()
                .any(|(_, action)| matches!(action, HitAction::SelectionOpenUrl(_))),
            "{extras:?}"
        );
        assert!(
            !extras.iter().any(|(label, _)| label == en_output),
            "{extras:?}"
        );
        assert!(selection_extras_for(&term, None, Lang::En).is_empty());
    }
