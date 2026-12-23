//! Kitty Unicode placeholder (`U+10EEEE`) cell decoding.

use crate::color::{Cell, Color};

/// Canonical table of combining diacritics used by Kitty's Unicode
/// placeholder protocol to encode row, column and the high image-id byte.
pub const DIACRITICS: [u32; 297] = [
    0x0305, 0x030D, 0x030E, 0x0310, 0x0312, 0x033D, 0x033E, 0x033F,
    0x0346, 0x034A, 0x034B, 0x034C, 0x0350, 0x0351, 0x0352, 0x0357,
    0x035B, 0x0363, 0x0364, 0x0365, 0x0366, 0x0367, 0x0368, 0x0369,
    0x036A, 0x036B, 0x036C, 0x036D, 0x036E, 0x036F, 0x0483, 0x0484,
    0x0485, 0x0486, 0x0487, 0x0592, 0x0593, 0x0594, 0x0595, 0x0597,
    0x0598, 0x0599, 0x059C, 0x059D, 0x059E, 0x059F, 0x05A0, 0x05A1,
    0x05A8, 0x05A9, 0x05AB, 0x05AC, 0x05AF, 0x05C4, 0x0610, 0x0611,
    0x0612, 0x0613, 0x0614, 0x0615, 0x0616, 0x0617, 0x0657, 0x0658,
    0x0659, 0x065A, 0x065B, 0x065D, 0x065E, 0x06D6, 0x06D7, 0x06D8,
    0x06D9, 0x06DA, 0x06DB, 0x06DC, 0x06DF, 0x06E0, 0x06E1, 0x06E2,
    0x06E4, 0x06E7, 0x06E8, 0x06EB, 0x06EC, 0x0730, 0x0732, 0x0733,
    0x0735, 0x0736, 0x073A, 0x073D, 0x073F, 0x0740, 0x0741, 0x0743,
    0x0745, 0x0747, 0x0749, 0x074A, 0x07EB, 0x07EC, 0x07ED, 0x07EE,
    0x07EF, 0x07F0, 0x07F1, 0x07F3, 0x0816, 0x0817, 0x0818, 0x0819,
    0x081B, 0x081C, 0x081D, 0x081E, 0x081F, 0x0820, 0x0821, 0x0822,
    0x0823, 0x0825, 0x0826, 0x0827, 0x0829, 0x082A, 0x082B, 0x082C,
    0x082D, 0x0897, 0x0898, 0x089C, 0x089D, 0x089E, 0x089F, 0x08CA,
    0x08CB, 0x08CC, 0x08CD, 0x08CE, 0x08D4, 0x08D5, 0x08D6, 0x08D7,
    0x08D8, 0x08D9, 0x08DA, 0x08DB, 0x08DC, 0x08DD, 0x08DE, 0x08DF,
    0x08E0, 0x08E1, 0x08E4, 0x08E5, 0x08E7, 0x08E8, 0x08EA, 0x08EB,
    0x08EC, 0x08F3, 0x08F4, 0x08F5, 0x08F7, 0x08F8, 0x08FB, 0x08FC,
    0x08FD, 0x08FE, 0x08FF, 0x0951, 0x0953, 0x0954, 0x09FE, 0x0F82,
    0x0F83, 0x0F86, 0x0F87, 0x135D, 0x135E, 0x135F, 0x17DD, 0x193A,
    0x1A17, 0x1A75, 0x1A76, 0x1A77, 0x1A78, 0x1A79, 0x1A7A, 0x1A7B,
    0x1A7C, 0x1AB0, 0x1AB1, 0x1AB2, 0x1AB3, 0x1AB4, 0x1ABB, 0x1ABC,
    0x1AC1, 0x1AC2, 0x1AC5, 0x1AC6, 0x1AC7, 0x1AC8, 0x1AC9, 0x1ACB,
    0x1ACC, 0x1ACD, 0x1ACE, 0x1ACF, 0x1AD0, 0x1AD1, 0x1AD2, 0x1AD3,
    0x1AD4, 0x1AD5, 0x1AD6, 0x1AD7, 0x1AD8, 0x1AD9, 0x1ADA, 0x1ADB,
    0x1ADC, 0x1AE0, 0x1AE1, 0x1AE2, 0x1AE3, 0x1AE4, 0x1AE5, 0x1AE7,
    0x1AE8, 0x1AE9, 0x1AEA, 0x1B6B, 0x1B6D, 0x1B6E, 0x1B6F, 0x1B70,
    0x1B71, 0x1B72, 0x1B73, 0x1CD0, 0x1CD1, 0x1CD2, 0x1CDA, 0x1CDB,
    0x1CE0, 0x1CF4, 0x1CF8, 0x1CF9, 0x1DC0, 0x1DC1, 0x1DC3, 0x1DC4,
    0x1DC5, 0x1DC6, 0x1DC7, 0x1DC8, 0x1DC9, 0x1DCB, 0x1DCC, 0x1DD1,
    0x1DD2, 0x1DD3, 0x1DD4, 0x1DD5, 0x1DD6, 0x1DD7, 0x1DD8, 0x1DD9,
    0x1DDA, 0x1DDB, 0x1DDC, 0x1DDD, 0x1DDE, 0x1DDF, 0x1DE0, 0x1DE1,
    0x1DE2, 0x1DE3, 0x1DE4, 0x1DE5, 0x1DE6, 0x1DE7, 0x1DE8, 0x1DE9,
    0x1DEA, 0x1DEB, 0x1DEC, 0x1DED, 0x1DEE, 0x1DEF, 0x1DF0, 0x1DF1,
    0x1DF2,
];

pub fn diacritic_index(ch: char) -> Option<usize> {
    let code = ch as u32;
    DIACRITICS.binary_search(&code).ok()
}

pub fn diacritic_char(index: usize) -> Option<char> {
    DIACRITICS.get(index).and_then(|&c| char::from_u32(c))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaceholderInfo {
    pub image_id: u32,
    pub placement_id: u32,
    pub row: usize,
    pub col: usize,
}

/// Decoded placeholder cell including the raw MSB and colors needed to
/// apply Kitty's left-to-right inheritance rules to the next cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaceholderCell {
    pub info: PlaceholderInfo,
    pub msb: Option<usize>,
    pub fg: Color,
    pub underline: Color,
}

fn encoded_id(color: Color) -> u32 {
    match color {
        Color::Default => 0,
        Color::Indexed(i) => i as u32,
        Color::Rgb(r, g, b) => ((r as u32) << 16) | ((g as u32) << 8) | b as u32,
    }
}

/// Decode a cell containing `U+10EEEE`, inheriting omitted row/column/MSB
/// diacritics from `prev` according to the Kitty placeholder rules.
pub fn decode_placeholder_cell_in_run(
    cell: &Cell,
    prev: Option<&PlaceholderCell>,
) -> Option<PlaceholderCell> {
    if cell.ch != '\u{10EEEE}' {
        return None;
    }
    let indices: Vec<usize> = cell
        .extra
        .as_deref()
        .into_iter()
        .flat_map(str::chars)
        .filter_map(diacritic_index)
        .take(3)
        .collect();
    let same_colors = prev.is_some_and(|p| p.fg == cell.fg && p.underline == cell.underline_color);
    let (row, col, msb) = match indices.as_slice() {
        [] => match prev.filter(|_| same_colors) {
            Some(p) => (
                p.info.row,
                p.info.col.saturating_add(1),
                p.msb,
            ),
            None => (0, 0, None),
        },
        [row] => {
            let (col, msb) = match prev.filter(|p| same_colors && p.info.row == *row) {
                Some(p) => (p.info.col.saturating_add(1), p.msb),
                None => (0, None),
            };
            (*row, col, msb)
        }
        [row, col, msb] => (*row, *col, Some(*msb)),
        [row, col] => {
            let msb = prev
                .filter(|p| {
                    same_colors
                        && p.info.row == *row
                        && p.info.col.saturating_add(1) == *col
                })
                .and_then(|p| p.msb);
            (*row, *col, msb)
        }
        _ => unreachable!(),
    };
    let mut image_id = encoded_id(cell.fg);
    if let Some(msb) = msb {
        image_id |= ((msb as u32) & 0xff) << 24;
    }
    let placement_id = encoded_id(cell.underline_color);
    Some(PlaceholderCell {
        info: PlaceholderInfo {
            image_id,
            placement_id,
            row,
            col,
        },
        msb,
        fg: cell.fg,
        underline: cell.underline_color,
    })
}

/// Decode a single cell containing `U+10EEEE` into the image/placement and
/// grid cell it references. Row and column come from the first two diacritics
/// in `cell.extra`; an optional third diacritic supplies the high byte of the
/// image id.
pub fn decode_placeholder_cell(cell: &Cell) -> Option<PlaceholderInfo> {
    decode_placeholder_cell_in_run(cell, None).map(|c| c.info)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Pen;

    #[test]
    fn diacritic_table_is_sorted_and_roundtrips() {
        assert!(DIACRITICS.windows(2).all(|w| w[0] < w[1]));
        for (i, &code) in DIACRITICS.iter().enumerate() {
            let ch = char::from_u32(code).unwrap();
            assert_eq!(diacritic_index(ch), Some(i));
            assert_eq!(diacritic_char(i), Some(ch));
        }
        assert_eq!(DIACRITICS[0], 0x0305);
        assert_eq!(DIACRITICS[1], 0x030D);
    }

    #[test]
    fn placeholder_cell_decodes_colors_and_diacritics() {
        let mut cell = Cell::blank(&Pen::default());
        cell.ch = '\u{10EEEE}';
        cell.fg = Color::Rgb(0x12, 0x34, 0x56);
        cell.underline_color = Color::Indexed(7);
        let row = diacritic_char(3).unwrap();
        let col = diacritic_char(9).unwrap();
        let msb = diacritic_char(4).unwrap();
        let mut extra = String::new();
        extra.push(row);
        extra.push(col);
        cell.extra = Some(extra.into_boxed_str());
        let info = decode_placeholder_cell(&cell).unwrap();
        assert_eq!(info.image_id, 0x123456);
        assert_eq!(info.placement_id, 7);
        assert_eq!((info.row, info.col), (3, 9));

        cell.extra = Some(format!("{row}{col}{msb}").into_boxed_str());
        let info = decode_placeholder_cell(&cell).unwrap();
        assert_eq!(info.image_id, 0x04123456);
    }

    #[test]
    fn placeholder_inheritance_fills_omitted_diacritics() {
        let mut cell = Cell::blank(&Pen::default());
        cell.ch = '\u{10EEEE}';
        cell.fg = Color::Indexed(42);
        cell.underline_color = Color::Indexed(7);
        let row = diacritic_char(3).unwrap();
        let col = diacritic_char(9).unwrap();
        let msb_char = diacritic_char(2).unwrap();
        cell.extra = Some(format!("{row}{col}{msb_char}").into_boxed_str());
        let first = decode_placeholder_cell_in_run(&cell, None).unwrap();

        // No diacritics: inherit row and MSB, column + 1.
        cell.extra = None;
        let second = decode_placeholder_cell_in_run(&cell, Some(&first)).unwrap();
        assert_eq!(second.info.image_id, 0x0200002A);
        assert_eq!((second.info.row, second.info.col), (3, 10));

        // Row only: inherit column + 1 and MSB.
        cell.extra = Some(row.to_string().into_boxed_str());
        let third = decode_placeholder_cell_in_run(&cell, Some(&first)).unwrap();
        assert_eq!((third.info.row, third.info.col), (3, 10));
        assert_eq!(third.info.image_id, 0x0200002A);

        // Row + column: inherit MSB only when the column follows the previous.
        let next_col = diacritic_char(10).unwrap();
        cell.extra = Some(format!("{row}{next_col}").into_boxed_str());
        let fourth = decode_placeholder_cell_in_run(&cell, Some(&first)).unwrap();
        assert_eq!((fourth.info.row, fourth.info.col), (3, 10));
        assert_eq!(fourth.info.image_id, 0x0200002A);
        cell.extra = Some(format!("{row}{col}").into_boxed_str());
        let fifth = decode_placeholder_cell_in_run(&cell, Some(&first)).unwrap();
        assert_eq!(fifth.info.image_id, 42);
        assert_eq!((fifth.info.row, fifth.info.col), (3, 9));
    }
}
