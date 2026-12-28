//! Classification of terminal glyphs that are drawn procedurally on the GPU
//! instead of through the font atlas.

/// GPU shape family used by [`crate::scene::Quad`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum ProceduralKind {
    #[default]
    None = 0,
    BoxDrawing = 1,
    Block = 2,
    Braille = 3,
    Powerline = 4,
    Undercurl = 5,
}

/// A glyph that can be rendered as a procedural GPU shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProceduralGlyph {
    pub kind: ProceduralKind,
    pub code: u32,
    /// Box-drawing arm/dash descriptor: two bits per direction
    /// (`left`, `right`, `up`, `down`) encoding 0 = none, 1 = light,
    /// 2 = heavy, 3 = double; bits 8..10 hold the dash count.
    pub descriptor: u32,
}

impl ProceduralGlyph {
    /// Pattern payload uploaded to the shader (`pattern: vec4<f32>`).
    ///
    /// * box: `[descriptor, light_thickness, code, 0]`
    /// * block/braille/powerline: `[0, light_thickness, code, 0]`
    /// * undercurl: `[amplitude, thickness, cycles, 0]`
    pub fn pattern(self, line_thickness: f32) -> [f32; 4] {
        match self.kind {
            ProceduralKind::BoxDrawing => [
                self.descriptor as f32,
                line_thickness,
                self.code as f32,
                0.0,
            ],
            ProceduralKind::Block | ProceduralKind::Braille | ProceduralKind::Powerline => {
                [0.0, line_thickness, self.code as f32, 0.0]
            }
            ProceduralKind::Undercurl | ProceduralKind::None => [0.0, line_thickness, 1.0, 0.0],
        }
    }
}

/// Box-drawing descriptors for U+2500..=U+257F.
///
/// Arcs (U+256D..=U+2570) and diagonals (U+2571..=U+2573) carry a zero
/// descriptor because the shader keys off the code point for those shapes.
const BOX_DESCRIPTORS: [u16; 128] = [
    0x005, 0x00A, 0x050, 0x0A0, 0x305, 0x30A, 0x350, 0x3A0, 0x405, 0x40A, 0x450, 0x4A0, 0x044,
    0x048, 0x084, 0x088, 0x041, 0x042, 0x081, 0x082, 0x014, 0x018, 0x024, 0x028, 0x011, 0x012,
    0x021, 0x022, 0x054, 0x058, 0x064, 0x094, 0x0A4, 0x068, 0x098, 0x0A8, 0x051, 0x052, 0x061,
    0x091, 0x0A1, 0x062, 0x092, 0x0A2, 0x045, 0x046, 0x049, 0x04A, 0x085, 0x086, 0x089, 0x08A,
    0x015, 0x016, 0x019, 0x01A, 0x025, 0x026, 0x029, 0x02A, 0x055, 0x056, 0x059, 0x05A, 0x065,
    0x095, 0x0A5, 0x066, 0x069, 0x096, 0x099, 0x06A, 0x09A, 0x0A6, 0x0A9, 0x0AA, 0x205, 0x20A,
    0x250, 0x2A0, 0x00F, 0x0F0, 0x04C, 0x0C4, 0x0CC, 0x043, 0x0C1, 0x0C3, 0x01C, 0x034, 0x03C,
    0x013, 0x031, 0x033, 0x05C, 0x0F4, 0x0FC, 0x053, 0x0F1, 0x0F3, 0x04F, 0x0C5, 0x0CF, 0x01F,
    0x035, 0x03F, 0x05F, 0x0F5, 0x0FF, 0x000, 0x000, 0x000, 0x000, 0x000, 0x000, 0x000, 0x001,
    0x010, 0x004, 0x040, 0x002, 0x020, 0x008, 0x080, 0x009, 0x090, 0x006, 0x060,
];

/// Return the procedural description for `ch`, if Darky draws it on the GPU.
pub fn procedural_glyph(ch: char) -> Option<ProceduralGlyph> {
    let code = ch as u32;
    match code {
        0x2500..=0x257F => Some(ProceduralGlyph {
            kind: ProceduralKind::BoxDrawing,
            code,
            descriptor: BOX_DESCRIPTORS[(code - 0x2500) as usize] as u32,
        }),
        0x2580..=0x259F => Some(ProceduralGlyph {
            kind: ProceduralKind::Block,
            code,
            descriptor: 0,
        }),
        0x2800..=0x28FF => Some(ProceduralGlyph {
            kind: ProceduralKind::Braille,
            code,
            descriptor: 0,
        }),
        0xE0B0..=0xE0B3 => Some(ProceduralGlyph {
            kind: ProceduralKind::Powerline,
            code,
            descriptor: 0,
        }),
        _ => None,
    }
}

/// Build the pattern for a smooth sine undercurl.
pub fn undercurl_pattern(amplitude: f32, thickness: f32) -> [f32; 4] {
    [amplitude.max(0.0), thickness.max(1.0), 1.0, 0.0]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc(ch: char) -> u32 {
        let g = procedural_glyph(ch).expect("procedural glyph");
        assert_eq!(g.kind, ProceduralKind::BoxDrawing);
        g.descriptor
    }

    #[test]
    fn classifies_supported_ranges() {
        for code in 0x2500..=0x257F {
            let g = procedural_glyph(char::from_u32(code).unwrap()).unwrap();
            assert_eq!(g.kind, ProceduralKind::BoxDrawing);
            assert_eq!(g.code, code);
        }
        for code in 0x2580..=0x259F {
            assert_eq!(
                procedural_glyph(char::from_u32(code).unwrap())
                    .unwrap()
                    .kind,
                ProceduralKind::Block
            );
        }
        for code in 0x2800..=0x28FF {
            assert_eq!(
                procedural_glyph(char::from_u32(code).unwrap())
                    .unwrap()
                    .kind,
                ProceduralKind::Braille
            );
        }
        assert_eq!(
            procedural_glyph('').unwrap().kind,
            ProceduralKind::Powerline
        );
        assert_eq!(
            procedural_glyph('').unwrap().kind,
            ProceduralKind::Powerline
        );
        assert_eq!(procedural_glyph('A'), None);
        assert_eq!(procedural_glyph('あ'), None);
        assert_eq!(procedural_glyph(''), None);
    }

    #[test]
    fn box_drawing_descriptors_match_arms() {
        assert_eq!(desc('─'), 0x005);
        assert_eq!(desc('━'), 0x00A);
        assert_eq!(desc('│'), 0x050);
        assert_eq!(desc('┃'), 0x0A0);
        assert_eq!(desc('┄'), 0x305);
        assert_eq!(desc('┉'), 0x40A);
        assert_eq!(desc('┌'), 0x044);
        assert_eq!(desc('┐'), 0x041);
        assert_eq!(desc('└'), 0x014);
        assert_eq!(desc('┘'), 0x011);
        assert_eq!(desc('┼'), 0x055);
        assert_eq!(desc('╋'), 0x0AA);
        assert_eq!(desc('╬'), 0x0FF);
        assert_eq!(desc('╔'), 0x0CC);
        assert_eq!(desc('╝'), 0x033);
        assert_eq!(desc('║'), 0x0F0);
        assert_eq!(desc('═'), 0x00F);
        assert_eq!(desc('╭'), 0);
        assert_eq!(desc('╳'), 0);
        assert_eq!(desc('╴'), 0x001);
        assert_eq!(desc('╵'), 0x010);
        assert_eq!(desc('╶'), 0x004);
        assert_eq!(desc('╷'), 0x040);
        assert_eq!(desc('╼'), 0x009);
        assert_eq!(desc('╿'), 0x060);
    }

    #[test]
    fn pattern_layout_is_stable() {
        let g = procedural_glyph('┼').unwrap();
        assert_eq!(g.pattern(1.5), [0x055 as f32, 1.5, '┼' as u32 as f32, 0.0]);
        let b = procedural_glyph('█').unwrap();
        assert_eq!(b.pattern(1.0), [0.0, 1.0, 0x2588 as f32, 0.0]);
        assert_eq!(undercurl_pattern(2.0, 0.5), [2.0, 1.0, 1.0, 0.0]);
    }
}
