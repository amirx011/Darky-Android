use crate::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExportFormat {
    Txt,
    Html,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) struct ExportStyle {
    pub(crate) fg: Option<[u8; 3]>,
    pub(crate) bg: Option<[u8; 3]>,
    pub(crate) bold: bool,
    pub(crate) dim: bool,
    pub(crate) italic: bool,
    pub(crate) underline: bool,
    pub(crate) blink: bool,
    pub(crate) reverse: bool,
    pub(crate) hidden: bool,
    pub(crate) strike: bool,
    pub(crate) overline: bool,
}

pub(crate) fn html_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c if c.is_control() && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

/// Export scrollback + screen as VT text with SGR attributes or as a
/// self-contained HTML document.
pub(crate) fn export_scrollback(term: &Terminal, format: ExportFormat) -> String {
    let lines = term.searchable_lines();
    let default_bg = term.theme_default_bg();
    let default_fg = term.theme_default_fg();
    let mut html = String::new();
    if format == ExportFormat::Html {
        html.push_str("<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\">\n<title>Darky export</title>\n<style>");
        html.push_str(&format!(
            "body{{background:#{:02x}{:02x}{:02x};color:#{:02x}{:02x}{:02x};margin:24px;}}pre{{font-family:ui-monospace,'JetBrains Mono',monospace;white-space:pre;line-height:1.35;}}",
            default_bg[0], default_bg[1], default_bg[2], default_fg[0], default_fg[1], default_fg[2]
        ));
        html.push_str("</style></head><body><pre>");
    }
    let mut out = String::new();
    let mut any = false;
    let mut pending_newline = false;
    for (_, line) in &lines {
        let mut rendered = String::new();
        let mut has_text = false;
        // Trim trailing blank cells that carry no attributes.
        let last = line
            .cells
            .iter()
            .rposition(|cell| {
                !cell.is_spacer()
                    && (!cell.text().trim().is_empty()
                        || !ExportStyle::for_cell(term, cell).is_default())
            })
            .map(|index| index + 1)
            .unwrap_or(0);
        let mut current = ExportStyle::default();
        let mut html_row = String::new();
        for cell in line.cells.iter().take(last) {
            if cell.is_spacer() {
                continue;
            }
            let text = cell.text();
            if !text.trim().is_empty() {
                has_text = true;
            }
            let style = ExportStyle::for_cell(term, cell);
            match format {
                ExportFormat::Txt => {
                    if style != current {
                        rendered.push_str(&style.sgr());
                        current = style;
                    }
                    rendered.push_str(&text);
                }
                ExportFormat::Html => {
                    if !style.is_default() {
                        html_row.push_str(&format!(
                            "<span style=\"{}\">{}</span>",
                            style.css(default_fg, default_bg),
                            html_escape(&text)
                        ));
                    } else {
                        html_row.push_str(&html_escape(&text));
                    }
                }
            }
        }
        if !any && !has_text && rendered.is_empty() && html_row.is_empty() {
            continue;
        }
        any = true;
        if pending_newline {
            if format == ExportFormat::Html {
                html.push('\n');
            } else {
                out.push('\n');
            }
        }
        match format {
            ExportFormat::Txt => {
                if current != ExportStyle::default() {
                    rendered.push_str("\x1b[0m");
                }
                out.push_str(&rendered);
            }
            ExportFormat::Html => html.push_str(&html_row),
        }
        pending_newline = !line.wrapped;
    }
    // Drop trailing empty lines.
    match format {
        ExportFormat::Txt => {
            while out.ends_with('\n') || out.ends_with(' ') {
                if out.ends_with('\n') {
                    out.pop();
                } else {
                    break;
                }
            }
            out.push('\n');
        }
        ExportFormat::Html => {
            let mut body = html.strip_suffix('\n').unwrap_or(&html).to_string();
            body.push_str("</pre></body></html>\n");
            return body;
        }
    }
    out
}
