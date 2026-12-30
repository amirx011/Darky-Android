use super::*;

impl App {
    /// Refresh the cached selection-metadata actions only when the active
    /// tab's selection key changes. `App::draw()` calls this every frame; the
    /// full `selection_text_for()` scan (which can copy the entire scrollback
    /// on Select All) must not run per frame.
    pub(crate) fn refresh_selection_extras(&mut self) {
        let key = self
            .tabs
            .get(self.active)
            .and_then(|tab| selection_extras_cache_key(tab.id, tab.selection, self.lang));
        if key == self.selection_extras_key {
            return;
        }
        let extras = self.compute_selection_extras();
        self.selection_extras = extras;
        self.selection_extras_key = key;
    }

    pub(super) fn compute_selection_extras(&self) -> Vec<(String, HitAction)> {
        let Some(tab) = self.tabs.get(self.active) else {
            return Vec::new();
        };
        selection_extras_for(&tab.terminal, tab.selection, self.lang)
    }

    pub(crate) fn select_output_block_for_selection(&mut self) {
        let range = {
            let Some(tab) = self.tabs.get(self.active) else {
                return;
            };
            let Some(selection) = tab.selection else {
                return;
            };
            let ((start_row, _), (end_row, _)) = selection.normalized();
            let marks = tab.terminal.shell_marks();
            command_output_range(marks, start_row as i64)
                .or_else(|| command_output_range(marks, end_row as i64))
                .or_else(|| last_command_output_range(marks))
        };
        let Some((start, end)) = range else {
            return;
        };
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        let max_col = tab.terminal.cols.saturating_sub(1);
        tab.selection = Some(Selection {
            anchor: (start as usize, 0),
            head: (end.saturating_sub(1) as usize, max_col),
            mode: SelectionMode::Linear,
        });
        self.request_redraw();
    }

    pub(crate) fn share_selection(&mut self) {
        let msg = messages(self.lang);
        let Some(text) = self
            .tabs
            .get(self.active)
            .and_then(|tab| self.selection_text(tab))
        else {
            self.show_toast(msg.nothing_to_copy, true);
            return;
        };
        #[cfg(target_os = "android")]
        if crate::android::share_text(&text) {
            self.show_toast(msg.shared_selection, false);
            return;
        }
        if self.clipboard_store(text) {
            self.show_toast(msg.copied, false);
            self.request_redraw();
        } else {
            self.show_toast(msg.copy_failed, true);
        }
    }
}

pub(super) fn selection_extras_cache_key(
    tab_id: usize,
    selection: Option<Selection>,
    lang: Lang,
) -> Option<(usize, Selection, Lang)> {
    selection.map(|selection| (tab_id, selection, lang))
}

/// Pure selection-action computation: URL/OSC 8 detection plus shell output
/// block selection, using the active UI language for labels.
pub(crate) fn selection_extras_for(
    term: &Terminal,
    selection: Option<Selection>,
    lang: Lang,
) -> Vec<(String, HitAction)> {
    let msg = messages(lang);
    let mut extras = Vec::new();
    let Some(selection) = selection else {
        return extras;
    };
    let ((start_row, start_col), (end_row, _)) = selection.normalized();
    let selected_text = selection_text_for(term, Some(selection));
    let url = selected_text
        .as_deref()
        .map(str::trim)
        .filter(|text| looks_like_url(text))
        .map(str::to_string)
        .or_else(|| {
            let view_row = term.viewport_row(start_row)?;
            url_at_view_cell(term, view_row, start_col)
        })
        .or_else(|| {
            let line = term.absolute_line(start_row)?;
            let id = line.cells.get(start_col)?.hyperlink?;
            term.hyperlinks.get(&id).cloned()
        });
    if let Some(url) = url {
        extras.push((msg.open_url.to_string(), HitAction::SelectionOpenUrl(url)));
    }
    let marks = term.shell_marks();
    if command_output_range(marks, start_row as i64).is_some()
        || command_output_range(marks, end_row as i64).is_some()
    {
        extras.push((
            msg.select_output.to_string(),
            HitAction::SelectionOutputBlock,
        ));
    }
    #[cfg(target_os = "android")]
    if selected_text
        .as_deref()
        .is_some_and(|text| !text.is_empty())
    {
        extras.push((msg.share.to_string(), HitAction::SelectionShare));
    }
    extras
}
