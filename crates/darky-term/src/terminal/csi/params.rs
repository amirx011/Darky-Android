use super::*;

/// Parse `Pt;Pl;Pb;Pr` (1-based inclusive, zero/omitted = full extent).
pub(crate) fn param_rect(
    params: &[Vec<u16>],
    base: usize,
    cols: usize,
    rows: usize,
) -> Option<(usize, usize, usize, usize)> {
    if cols == 0 || rows == 0 {
        return None;
    }
    let raw = |idx: usize| -> usize {
        params
            .get(base + idx)
            .and_then(|g| g.first().copied())
            .unwrap_or(0) as usize
    };
    let top = raw(0).max(1).min(rows) - 1;
    let left = raw(1).max(1).min(cols) - 1;
    let bottom = if raw(2) == 0 {
        rows - 1
    } else {
        raw(2).min(rows) - 1
    };
    let right = if raw(3) == 0 {
        cols - 1
    } else {
        raw(3).min(cols) - 1
    };
    if bottom < top || right < left {
        return None;
    }
    Some((left, top, right, bottom))
}

pub(crate) fn apply_dec_attr(attrs: &mut crate::color::Attrs, code: u16, sub: u16, toggle: bool) {
    match code {
        0 if !toggle => {
            attrs.bold = false;
            attrs.dim = false;
            attrs.underline = UnderlineStyle::None;
            attrs.blink = false;
            attrs.reverse = false;
        }
        1 => attrs.bold = if toggle { !attrs.bold } else { true },
        4 => {
            let style = match sub {
                0 => UnderlineStyle::None,
                2 => UnderlineStyle::Double,
                3 => UnderlineStyle::Curly,
                4 => UnderlineStyle::Dotted,
                5 => UnderlineStyle::Dashed,
                _ => UnderlineStyle::Single,
            };
            if toggle {
                attrs.underline = if attrs.underline == UnderlineStyle::None {
                    style
                } else {
                    UnderlineStyle::None
                };
            } else {
                attrs.underline = style;
            }
        }
        5 => attrs.blink = if toggle { !attrs.blink } else { true },
        7 => attrs.reverse = if toggle { !attrs.reverse } else { true },
        21 if !toggle => attrs.underline = UnderlineStyle::Double,
        22 if !toggle => {
            attrs.bold = false;
            attrs.dim = false;
        }
        24 if !toggle => attrs.underline = UnderlineStyle::None,
        25 if !toggle => attrs.blink = false,
        27 if !toggle => attrs.reverse = false,
        _ => {}
    }
}

pub(crate) fn push_sgr_color(parts: &mut Vec<String>, color: Color, fg_base: u16, ext: u16) {
    match color {
        Color::Default => {}
        Color::Indexed(n) if ext != 58 && n < 8 => parts.push((fg_base + n as u16).to_string()),
        Color::Indexed(n) if ext != 58 && n < 16 => {
            parts.push((fg_base + 52 + (n - 8) as u16).to_string())
        }
        Color::Indexed(n) => {
            parts.push(ext.to_string());
            parts.push("5".to_string());
            parts.push(n.to_string());
        }
        Color::Rgb(r, g, b) => {
            parts.push(ext.to_string());
            parts.push("2".to_string());
            parts.push(r.to_string());
            parts.push(g.to_string());
            parts.push(b.to_string());
        }
    }
}

pub(crate) fn sgr_report(pen: &Pen) -> String {
    let mut parts: Vec<String> = vec!["0".to_string()];
    let a = &pen.attrs;
    if a.bold {
        parts.push("1".into());
    }
    if a.dim {
        parts.push("2".into());
    }
    if a.italic {
        parts.push("3".into());
    }
    match a.underline {
        UnderlineStyle::None => {}
        UnderlineStyle::Single => parts.push("4".into()),
        UnderlineStyle::Double => parts.push("21".into()),
        UnderlineStyle::Curly => parts.push("4:3".into()),
        UnderlineStyle::Dotted => parts.push("4:4".into()),
        UnderlineStyle::Dashed => parts.push("4:5".into()),
    }
    if a.blink {
        parts.push("5".into());
    }
    if a.reverse {
        parts.push("7".into());
    }
    if a.hidden {
        parts.push("8".into());
    }
    if a.strike {
        parts.push("9".into());
    }
    if a.overline {
        parts.push("53".into());
    }
    push_sgr_color(&mut parts, pen.fg, 30, 38);
    push_sgr_color(&mut parts, pen.bg, 40, 48);
    if pen.underline_color != Color::Default {
        push_sgr_color(&mut parts, pen.underline_color, 30, 58);
    }
    parts.join(";")
}

pub(crate) fn parse_params(raw: &[u8]) -> Vec<Vec<u16>> {
    if raw.is_empty() {
        return Vec::new();
    }
    let s = String::from_utf8_lossy(raw);
    let mut out = Vec::new();
    for group in s.split(';') {
        let mut vals = Vec::new();
        for part in group.split(':') {
            let v = if part.is_empty() {
                0
            } else {
                part.parse::<u32>().unwrap_or(0).min(u16::MAX as u32) as u16
            };
            vals.push(v);
        }
        out.push(vals);
    }
    out
}

pub(crate) fn parse_extended_color(
    groups: &[Vec<u16>],
    index: usize,
    _fg: bool,
) -> Option<(Color, usize)> {
    let group = groups.get(index)?;
    let mode = group.get(1).copied();
    if let Some(mode) = mode {
        match mode {
            2 => {
                if group.len() >= 6 {
                    return Some((
                        Color::Rgb(group[3] as u8, group[4] as u8, group[5] as u8),
                        0,
                    ));
                }
                if group.len() >= 5 {
                    return Some((
                        Color::Rgb(group[2] as u8, group[3] as u8, group[4] as u8),
                        0,
                    ));
                }
            }
            5 => {
                if let Some(v) = group.get(2) {
                    return Some((Color::Indexed(*v as u8), 0));
                }
            }
            _ => {}
        }
    }
    // Semicolon form: 38;5;n or 38;2;r;g;b
    let mode = groups.get(index + 1)?.first().copied()?;
    match mode {
        5 => {
            let idx = groups.get(index + 2)?.first().copied()? as u8;
            Some((Color::Indexed(idx), 2))
        }
        2 => {
            let r = groups.get(index + 2)?.first().copied()? as u8;
            let g = groups.get(index + 3)?.first().copied()? as u8;
            let b = groups.get(index + 4)?.first().copied()? as u8;
            Some((Color::Rgb(r, g, b), 4))
        }
        _ => None,
    }
}
