    use super::*;

    #[test]
    fn flow_resume_writes_xon_to_inactive_split_pane_only() {
        let mut focused = crate::test_tab(1, 1);
        focused.pty = Some(10);
        focused.flow_paused = true;
        let mut inactive = crate::test_tab(2, 1);
        inactive.pty = Some(20);
        inactive.flow_paused = true;
        let mut tabs = vec![focused, inactive];

        let inactive_pane_id = tabs[1].id;
        let action = HitAction::FlowResume(inactive_pane_id);
        let tab_id = match action {
            HitAction::FlowResume(tab_id) => tab_id,
            other => panic!("unexpected action: {other:?}"),
        };
        let mut writes = Vec::new();
        resume_flow_on_pane(&mut tabs, tab_id, |pty_id, bytes| {
            writes.push((pty_id, bytes.to_vec()));
        });

        assert_eq!(writes, vec![(20, vec![0x11])]);
        assert!(tabs[0].flow_paused, "focused pane must remain paused");
        assert!(!tabs[1].flow_paused, "inactive pane must resume");
    }
