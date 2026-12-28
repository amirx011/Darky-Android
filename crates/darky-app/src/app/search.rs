use crate::*;

pub(crate) fn canonical_plus(binding: &str) -> String {
    if binding.ends_with("+=") && binding.contains("shift+") {
        binding.replace("shift+", "")
    } else {
        binding.to_string()
    }
}

/// Given OSC 133 marks and a clicked absolute line, return the half-open
/// line range of the output belonging to the command under the cursor.
pub(crate) fn command_output_range(marks: &[ShellMark], clicked: i64) -> Option<(u64, u64)> {
    let mut blocks: Vec<(u64, u64)> = Vec::new();
    let mut open: Option<u64> = None;
    for mark in marks {
        if mark.kind == 'C' {
            open = Some(mark.abs_row);
        } else if mark.kind == 'D' {
            if let Some(start) = open.take() {
                if mark.abs_row > start {
                    blocks.push((start, mark.abs_row));
                }
            }
        }
    }
    // Clicking inside a command's output selects exactly that block.
    if let Some(&(start, end)) = blocks
        .iter()
        .find(|(start, end)| clicked >= *start as i64 && clicked < *end as i64)
    {
        return Some((start, end));
    }
    // Clicking on a prompt line selects the output of the command that follows
    // that prompt, never the previous command's output as well.
    let on_prompt = marks
        .iter()
        .any(|mark| matches!(mark.kind, 'A' | 'B') && mark.abs_row as i64 == clicked);
    if on_prompt {
        return blocks
            .into_iter()
            .find(|(start, _)| *start as i64 >= clicked);
    }
    None
}

/// Line range (half-open) of the most recently finished command output.
pub(crate) fn last_command_output_range(marks: &[ShellMark]) -> Option<(u64, u64)> {
    let mut open: Option<u64> = None;
    let mut last = None;
    for mark in marks {
        if mark.kind == 'C' {
            open = Some(mark.abs_row);
        } else if mark.kind == 'D' {
            if let Some(start) = open.take() {
                if mark.abs_row > start {
                    last = Some((start, mark.abs_row));
                }
            }
        }
    }
    last
}

/// Pick the next marker in `dir` relative to the viewport top. Forward jumps
/// are capped at `max_forward` (the live-screen base when already at the
/// bottom), because markers past that base all map to scroll offset zero and
/// would otherwise be re-selected forever.
pub(crate) fn select_jump_target<I>(
    targets: I,
    top_abs: u64,
    max_forward: u64,
    dir: i32,
) -> Option<u64>
where
    I: IntoIterator<Item = u64>,
{
    if dir < 0 {
        targets.into_iter().filter(|&line| line < top_abs).max()
    } else {
        targets
            .into_iter()
            .filter(|&line| line > top_abs && line <= max_forward)
            .min()
    }
}

/// Next non-zero exit code mark in `dir` relative to the viewport top.
pub(crate) fn error_jump_target(
    marks: &[ShellMark],
    top_abs: u64,
    max_forward: u64,
    dir: i32,
) -> Option<u64> {
    let errors = marks.iter().filter_map(|mark| {
        (mark.kind == 'D' && matches!(mark.exit_code, Some(code) if code != 0))
            .then_some(mark.abs_row)
    });
    select_jump_target(errors, top_abs, max_forward, dir)
}

/// Extract the text of the most recently finished command output.
pub(crate) fn last_output_text(term: &Terminal) -> Option<String> {
    let (start, end) = last_command_output_range(term.shell_marks())?;
    let max_col = term.cols.saturating_sub(1);
    selection_text_for(
        term,
        Some(Selection {
            anchor: (start as usize, 0),
            head: (end.saturating_sub(1) as usize, max_col),
            mode: SelectionMode::Linear,
        }),
    )
}

pub(crate) const SEARCH_MATCH_CAP: usize = 20_000;

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn search_terminal(
    term: &Terminal,
    query: &str,
    case_sensitive: bool,
    use_regex: bool,
) -> Vec<SearchMatch> {
    search_terminal_with(term, query, case_sensitive, use_regex, false)
}

pub(crate) fn search_terminal_with(
    term: &Terminal,
    query: &str,
    case_sensitive: bool,
    use_regex: bool,
    whole_word: bool,
) -> Vec<SearchMatch> {
    let mut matches = Vec::new();
    if query.is_empty() {
        return matches;
    }
    let mut pattern = if use_regex {
        query.to_string()
    } else {
        regex::escape(query)
    };
    if whole_word {
        pattern = format!(r"\b(?:{pattern})\b");
    }
    let Ok(re) = regex::RegexBuilder::new(&pattern)
        .case_insensitive(!case_sensitive)
        .size_limit(256 * 1024)
        .build()
    else {
        return matches;
    };
    // Soft-wrapped rows form one logical line so matches can span wraps.
    let lines = term.searchable_lines();
    let mut groups: Vec<Vec<(u64, &Line)>> = Vec::new();
    let mut current: Vec<(u64, &Line)> = Vec::new();
    for (row, line) in lines {
        let continues = current.last().is_some_and(|(_, prev)| prev.wrapped);
        if !continues && !current.is_empty() {
            groups.push(std::mem::take(&mut current));
        }
        current.push((row, line));
    }
    if !current.is_empty() {
        groups.push(current);
    }

    for group in groups.into_iter().rev() {
        let mut text = String::new();
        let mut owners: Vec<(u64, usize)> = Vec::new();
        for &(row, line) in &group {
            for (col, cell) in line.cells.iter().enumerate() {
                if cell.is_spacer() {
                    continue;
                }
                let before = text.len();
                text.push(cell.ch);
                if let Some(extra) = &cell.extra {
                    text.push_str(extra);
                }
                let added = text[before..].chars().count();
                for _ in 0..added {
                    owners.push((row, col));
                }
            }
        }
        let group_matches: Vec<_> = re.find_iter(&text).collect();
        for m in group_matches.into_iter().rev() {
            if m.end() <= m.start() || m.start() >= text.len() {
                continue;
            }
            let start_char = text[..m.start()].chars().count();
            let end_char = text[..m.end()].chars().count();
            let Some(&(start_row, start_col)) = owners.get(start_char) else {
                continue;
            };
            let (end_row, end_col) = owners
                .get(end_char.saturating_sub(1))
                .copied()
                .unwrap_or((start_row, start_col));
            let end = if end_row == start_row {
                end_col + 1
            } else {
                // Cross-wrap matches highlight from their start column to
                // the end of their first physical row.
                group
                    .iter()
                    .find(|(row, _)| *row == start_row)
                    .map(|(_, line)| line.cells.len())
                    .unwrap_or(start_col + 1)
            };
            matches.push(SearchMatch {
                abs_row: start_row,
                start: start_col,
                end: end.max(start_col + 1),
            });
            if matches.len() >= SEARCH_MATCH_CAP {
                matches.reverse();
                return matches;
            }
        }
    }
    matches.reverse();
    matches
}

/// Find a plain URL touching the given viewport cell, including URLs that
/// were soft-wrapped over several rows.
pub(crate) fn url_at_view_cell(
    term: &Terminal,
    view_row: usize,
    view_col: usize,
) -> Option<String> {
    if view_row >= term.rows || view_col >= term.cols {
        return None;
    }
    let scroll = term.scroll_offset;
    let mut first = view_row;
    while first > 0 {
        let prev = term.view_line(first - 1, scroll)?;
        if !prev.wrapped {
            break;
        }
        first -= 1;
    }
    let mut text = String::new();
    let mut cells: Vec<(usize, usize)> = Vec::new();
    let mut row = first;
    loop {
        let line = term.view_line(row, scroll)?;
        for (col, cell) in line.cells.iter().enumerate() {
            if cell.is_spacer() {
                continue;
            }
            let before = text.len();
            text.push(cell.ch);
            if let Some(extra) = &cell.extra {
                text.push_str(extra);
            }
            let added = text[before..].chars().count();
            for _ in 0..added {
                cells.push((row, col));
            }
        }
        if !line.wrapped || row + 1 >= term.rows {
            break;
        }
        row += 1;
    }
    for (start, end, url) in find_urls(&text) {
        let start_char = text[..start].chars().count();
        let end_char = text[..end].chars().count();
        let hit = cells
            .get(start_char..end_char)
            .is_some_and(|slice| slice.contains(&(view_row, view_col)));
        if hit {
            return Some(url);
        }
    }
    None
}
