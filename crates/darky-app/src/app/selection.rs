use crate::*;

pub(crate) fn is_word_char_in(c: char, word_chars: &str) -> bool {
    c.is_alphanumeric() || word_chars.contains(c)
}

pub(crate) fn word_selection_in_line(
    line: &Line,
    abs: usize,
    col: usize,
    word_chars: &str,
) -> Selection {
    let mut col = col.min(line.cells.len().saturating_sub(1));
    if col > 0 && line.cells.get(col).is_some_and(|c| c.is_spacer()) {
        col -= 1;
    }
    let clicked = line.cells.get(col).map(|c| c.ch).unwrap_or(' ');
    if !is_word_char_in(clicked, word_chars) {
        return Selection {
            anchor: (abs, col),
            head: (abs, col),
            mode: SelectionMode::Linear,
        };
    }
    let mut start = col;
    while start > 0 {
        let Some(prev) = line.cells.get(start - 1) else {
            break;
        };
        if prev.is_spacer() {
            if start >= 2
                && line
                    .cells
                    .get(start - 2)
                    .is_some_and(|c| !c.is_spacer() && is_word_char_in(c.ch, word_chars))
            {
                start -= 2;
                continue;
            }
            break;
        }
        if is_word_char_in(prev.ch, word_chars) {
            start -= 1;
        } else {
            break;
        }
    }
    let mut end = col;
    if line.cells.get(end).is_some_and(|c| c.width >= 2)
        && line
            .cells
            .get(end + 1)
            .is_some_and(darky_term::Cell::is_spacer)
    {
        end += 1;
    }
    while line
        .cells
        .get(end + 1)
        .is_some_and(|c| !c.is_spacer() && is_word_char_in(c.ch, word_chars))
    {
        end += 1;
        if line.cells.get(end).is_some_and(|c| c.width >= 2)
            && line
                .cells
                .get(end + 1)
                .is_some_and(darky_term::Cell::is_spacer)
        {
            end += 1;
        }
    }
    Selection {
        anchor: (abs, start),
        head: (abs, end),
        mode: SelectionMode::Linear,
    }
}

pub(crate) fn word_selection_at_with(
    term: &Terminal,
    row: usize,
    col: usize,
    word_chars: &str,
) -> Option<Selection> {
    let line = term.view_line(row, term.scroll_offset)?;
    Some(word_selection_in_line(
        line,
        term.absolute_row(row),
        col,
        word_chars,
    ))
}

pub(crate) fn line_selection_at(term: &Terminal, row: usize) -> Option<Selection> {
    let line = term.view_line(row, term.scroll_offset)?;
    let abs = term.absolute_row(row);
    Some(Selection {
        anchor: (abs, 0),
        head: (abs, line.cells.len().saturating_sub(1)),
        mode: SelectionMode::Linear,
    })
}

pub(crate) fn line_has_text(line: &Line) -> bool {
    line.cells
        .iter()
        .any(|c| !c.is_spacer() && !c.ch.is_whitespace())
}

pub(crate) fn select_all_range(term: &Terminal) -> Option<Selection> {
    let lines = term.searchable_lines();
    let first = lines.iter().position(|(_, line)| line_has_text(line))?;
    let last = lines.iter().rposition(|(_, line)| line_has_text(line))?;
    let (first_row, _) = lines[first];
    let (last_row, last_line) = lines[last];
    let end_col = last_line.cells.len().saturating_sub(1);
    Some(Selection {
        anchor: (first_row as usize, 0),
        head: (last_row as usize, end_col),
        mode: SelectionMode::Linear,
    })
}

pub(crate) fn touch_selection_update(
    initial: Option<Selection>,
    anchor: Option<(usize, usize)>,
    head: (usize, usize),
) -> Option<Selection> {
    if let Some(initial) = initial {
        let (start, end) = initial.normalized();
        if head >= start && head <= end {
            Some(Selection {
                anchor: start,
                head: end,
                mode: SelectionMode::Linear,
            })
        } else if head < start {
            Some(Selection {
                anchor: end,
                head,
                mode: SelectionMode::Linear,
            })
        } else {
            Some(Selection {
                anchor: start,
                head,
                mode: SelectionMode::Linear,
            })
        }
    } else {
        anchor.map(|anchor| Selection {
            anchor,
            head,
            mode: SelectionMode::Linear,
        })
    }
}

pub(crate) fn line_plain_text(line: &Line) -> String {
    let mut out = String::new();
    for cell in &line.cells {
        if cell.is_spacer() {
            continue;
        }
        out.push_str(&cell.text());
    }
    out.trim_end_matches(' ').to_string()
}

pub(crate) fn lines_plain_text<'a>(lines: impl IntoIterator<Item = &'a Line>) -> String {
    let mut out = String::new();
    for (index, line) in lines.into_iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        out.push_str(&line_plain_text(line));
    }
    out
}

pub(crate) fn selection_text_for(term: &Terminal, selection: Option<Selection>) -> Option<String> {
    let selection = selection?;
    let mode = selection.mode;
    let ((r0, c0), (r1, c1)) = selection.normalized();
    let mut out = String::new();
    if mode == SelectionMode::Block {
        let c_min = c0.min(c1);
        let c_max = c0.max(c1);
        for abs_row in r0..=r1 {
            let Some(line) = term.absolute_line(abs_row) else {
                continue;
            };
            if abs_row > r0 {
                out.push('\n');
            }
            let end = c_max.min(line.cells.len().saturating_sub(1));
            let mut row_text = String::new();
            for col in c_min..=end {
                if let Some(cell) = line.cells.get(col) {
                    if cell.is_spacer() {
                        continue;
                    }
                    row_text.push_str(&cell.text());
                }
            }
            out.push_str(row_text.trim_end_matches(' '));
        }
        return if out.is_empty() { None } else { Some(out) };
    }
    for abs_row in r0..=r1 {
        let Some(line) = term.absolute_line(abs_row) else {
            continue;
        };
        let mut start_col = if abs_row == r0 { c0 } else { 0 };
        if start_col > 0
            && line
                .cells
                .get(start_col)
                .is_some_and(darky_term::Cell::is_spacer)
        {
            start_col -= 1;
        }
        if line.cells.is_empty() {
            if abs_row < r1 && !line.wrapped {
                out.push('\n');
            }
            continue;
        }
        let end = if abs_row == r1 {
            c1.min(line.cells.len().saturating_sub(1))
        } else {
            line.cells.len().saturating_sub(1)
        };
        let mut row_text = String::new();
        for col in start_col..=end {
            if let Some(cell) = line.cells.get(col) {
                if cell.is_spacer() {
                    continue;
                }
                row_text.push_str(&cell.text());
            }
        }
        let trimmed = row_text.trim_end_matches(' ');
        out.push_str(trimmed);
        if abs_row < r1 && !line.wrapped {
            out.push('\n');
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

pub(crate) fn restore_scroll_after_feed(
    term: &mut Terminal,
    offset_before: usize,
    pushed_before: u64,
) {
    if offset_before == 0 {
        return;
    }
    if term.scrolled_lines < pushed_before || term.scroll_offset == 0 {
        term.scroll_offset = 0;
    } else {
        let pushed = (term.scrolled_lines - pushed_before) as usize;
        term.scroll_offset = (offset_before + pushed).min(term.max_scroll_offset());
    }
}

/// Rebase absolute selection rows after the terminal drops saved scrollback
/// (ED 3 resets `scrolled_lines`). Selections touching erased history are
/// removed; selections on the visible screen shift to the new row base.
pub(crate) fn rebase_selection_after_scrolled_reset(
    selection: Option<Selection>,
    scrolled_before: u64,
    scrolled_after: u64,
) -> Option<Selection> {
    let selection = selection?;
    if scrolled_after >= scrolled_before {
        return Some(selection);
    }
    let removed = scrolled_before - scrolled_after;
    let anchor_row = selection.anchor.0 as u64;
    let head_row = selection.head.0 as u64;
    if anchor_row < removed || head_row < removed {
        return None;
    }
    Some(Selection {
        anchor: ((anchor_row - removed) as usize, selection.anchor.1),
        head: ((head_row - removed) as usize, selection.head.1),
        mode: selection.mode,
    })
}

/// Whether an absolute row is currently inside the terminal viewport.
pub(crate) fn terminal_row_in_viewport(term: &Terminal, abs_row: usize) -> bool {
    let top = term
        .scrolled_lines
        .saturating_sub(term.scroll_offset as u64);
    let bottom = top.saturating_add(term.rows.saturating_sub(1) as u64);
    let row = abs_row as u64;
    row >= top && row <= bottom
}

/// Whether the start and end selection handles correspond to endpoints that
/// are currently inside the viewport. Handles for off-screen endpoints are
/// hidden and cannot be dragged, so selecting part of a long range never
/// truncates the off-screen portion.
pub(crate) fn selection_handle_visibility(term: &Terminal, selection: Selection) -> (bool, bool) {
    let ((start_row, _), (end_row, _)) = selection.normalized();
    (
        terminal_row_in_viewport(term, start_row),
        terminal_row_in_viewport(term, end_row),
    )
}

/// Move one endpoint of a selection to `(abs_row, col)`.
///
/// Linear selections compare positions row-major. Block selections keep their
/// row and column bounds independent so dragging one corner cannot collapse
/// the other axis with a lexicographic tuple comparison.
pub(crate) fn update_selection_handle(
    selection: Selection,
    kind: SelectionHandle,
    abs_row: usize,
    col: usize,
) -> Selection {
    let ((start_row, start_col), (end_row, end_col)) = selection.normalized();
    let (anchor, head) = match kind {
        SelectionHandle::Start => {
            if selection.mode == SelectionMode::Block {
                ((abs_row.min(end_row), col.min(end_col)), (end_row, end_col))
            } else {
                ((abs_row, col).min((end_row, end_col)), (end_row, end_col))
            }
        }
        SelectionHandle::End => {
            if selection.mode == SelectionMode::Block {
                (
                    (start_row, start_col),
                    (abs_row.max(start_row), col.max(start_col)),
                )
            } else {
                (
                    (start_row, start_col),
                    (abs_row, col).max((start_row, start_col)),
                )
            }
        }
    };
    Selection {
        anchor,
        head,
        mode: selection.mode,
    }
}

pub(crate) fn view_selection(term: &Terminal, selection: Option<Selection>) -> Option<Selection> {
    let selection = selection?;
    let mode = selection.mode;
    let sel = selection.normalized();
    let rows = term.rows;
    let top = term
        .scrolled_lines
        .saturating_sub(term.scroll_offset as u64);
    let bottom = top.saturating_add(rows.saturating_sub(1) as u64);
    let start = sel.0 .0 as u64;
    let end = sel.1 .0 as u64;
    if end < top || start > bottom {
        return None;
    }
    let (anchor_row, anchor_col) = if start < top {
        (
            0,
            if mode == SelectionMode::Block {
                sel.0 .1
            } else {
                0
            },
        )
    } else {
        (term.viewport_row(sel.0 .0)?, sel.0 .1)
    };
    let (head_row, head_col) = if end > bottom {
        (
            rows.saturating_sub(1),
            if mode == SelectionMode::Block {
                sel.1 .1
            } else {
                term.cols.saturating_sub(1)
            },
        )
    } else {
        (term.viewport_row(sel.1 .0)?, sel.1 .1)
    };
    Some(Selection {
        anchor: (anchor_row, anchor_col),
        head: (head_row, head_col),
        mode,
    })
}
