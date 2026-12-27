//! Byte-oriented VT parser: C0 controls, ESC, CSI, OSC, DCS and APC strings.

use crate::terminal::Terminal;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Ground,
    Escape,
    EscapeIntermediate,
    CsiEntry,
    CsiParam,
    CsiIntermediate,
    CsiIgnore,
    Osc,
    OscEsc,
    Apc,
    ApcEsc,
    Dcs,
    DcsEsc,
    IgnoreString,
    IgnoreStringEsc,
}

pub struct Parser {
    state: State,
    prefix: Vec<u8>,
    params: Vec<u8>,
    intermediates: Vec<u8>,
    string: Vec<u8>,
    string_overflow: bool,
    string_utf8_need: u8,
    utf8_buf: [u8; 4],
    utf8_len: usize,
    utf8_need: usize,
}

impl Default for Parser {
    fn default() -> Self {
        Self {
            state: State::Ground,
            prefix: Vec::new(),
            params: Vec::new(),
            intermediates: Vec::new(),
            string: Vec::new(),
            string_overflow: false,
            string_utf8_need: 0,
            utf8_buf: [0; 4],
            utf8_len: 0,
            utf8_need: 0,
        }
    }
}

const MAX_OSC: usize = 6 * 1024 * 1024; // OSC 52 / Kitty OSC 5522 payloads
const MAX_DCS: usize = 8 * 1024 * 1024; // Sixel, DECRQSS and large DCS payloads
const MAX_APC: usize = 8 * 1024 * 1024; // one kitty-graphics chunk
const MAX_CSI_PARAMS: usize = 256;
const MAX_CSI_PREFIX: usize = 8;
const MAX_CSI_INTERMEDIATES: usize = 16;

fn utf8_lead_need(byte: u8) -> u8 {
    match byte {
        0xc2..=0xdf => 1,
        0xe0..=0xef => 2,
        0xf0..=0xf4 => 3,
        _ => 0,
    }
}

impl Parser {
    pub fn advance(&mut self, term: &mut Terminal, bytes: &[u8]) {
        let mut index = 0;
        while index < bytes.len() {
            // Fast path: printable ASCII in the ground state cannot start a
            // sequence, so hand whole runs straight to the printer.
            if self.state == State::Ground && self.utf8_len == 0 {
                let start = index;
                while index < bytes.len() && matches!(bytes[index], 0x20..=0x7e) {
                    index += 1;
                }
                if index > start {
                    for &byte in &bytes[start..index] {
                        term.print_char(byte as char);
                    }
                    continue;
                }
            }
            self.advance_byte(term, bytes[index]);
            index += 1;
        }
    }

    fn clear_sequence(&mut self) {
        self.prefix.clear();
        self.params.clear();
        self.intermediates.clear();
        self.string.clear();
        self.string_overflow = false;
        self.string_utf8_need = 0;
    }

    fn advance_string_utf8(&mut self, byte: u8) {
        if self.string_utf8_need > 0 && (byte & 0xc0) == 0x80 {
            self.string_utf8_need -= 1;
        } else {
            self.string_utf8_need = utf8_lead_need(byte);
        }
    }

    fn push_string_byte(&mut self, byte: u8, limit: usize) {
        self.advance_string_utf8(byte);
        if self.string.len() < limit {
            self.string.push(byte);
        } else {
            self.string_overflow = true;
        }
    }

    fn advance_byte(&mut self, term: &mut Terminal, byte: u8) {
        match self.state {
            State::Ground => self.ground(term, byte),
            State::Escape => self.escape(term, byte),
            State::EscapeIntermediate => match byte {
                0x20..=0x2f => {
                    if self.intermediates.len() < MAX_CSI_INTERMEDIATES {
                        self.intermediates.push(byte);
                    }
                }
                0x30..=0x7e => {
                    term.esc_dispatch(&self.intermediates, byte);
                    self.clear_sequence();
                    self.state = State::Ground;
                }
                0x1b => {
                    self.clear_sequence();
                    self.state = State::Escape;
                }
                0x18 | 0x1a => {
                    self.clear_sequence();
                    self.state = State::Ground;
                }
                0x00..=0x1f => term.execute_byte(byte),
                _ => {}
            },
            State::CsiEntry => match byte {
                0x3c..=0x3f => {
                    if self.prefix.len() < MAX_CSI_PREFIX {
                        self.prefix.push(byte);
                    }
                    self.state = State::CsiParam;
                }
                0x30..=0x3b => {
                    if self.params.len() < MAX_CSI_PARAMS {
                        self.params.push(byte);
                        self.state = State::CsiParam;
                    } else {
                        // Too many parameter bytes: ignore the whole
                        // sequence instead of silently dispatching a
                        // truncated (and potentially misleading) sequence.
                        self.clear_sequence();
                        self.state = State::CsiIgnore;
                    }
                }
                0x20..=0x2f => {
                    if self.intermediates.len() < MAX_CSI_INTERMEDIATES {
                        self.intermediates.push(byte);
                    }
                    self.state = State::CsiIntermediate;
                }
                0x40..=0x7e => {
                    term.csi_dispatch(&self.prefix, &self.params, &self.intermediates, byte);
                    self.clear_sequence();
                    self.state = State::Ground;
                }
                0x1b => {
                    self.clear_sequence();
                    self.state = State::Escape;
                }
                0x18 | 0x1a => {
                    self.clear_sequence();
                    self.state = State::Ground;
                }
                0x00..=0x1f => term.execute_byte(byte),
                _ => {}
            },
            State::CsiParam => match byte {
                0x30..=0x3b => {
                    if self.params.len() < MAX_CSI_PARAMS {
                        self.params.push(byte);
                    } else {
                        self.clear_sequence();
                        self.state = State::CsiIgnore;
                    }
                }
                0x3c..=0x3f => {
                    // Private markers are only valid before the parameter
                    // bytes; anywhere else the whole sequence is malformed.
                    self.clear_sequence();
                    self.state = State::CsiIgnore;
                }
                0x20..=0x2f => {
                    if self.intermediates.len() < MAX_CSI_INTERMEDIATES {
                        self.intermediates.push(byte);
                    }
                    self.state = State::CsiIntermediate;
                }
                0x40..=0x7e => {
                    term.csi_dispatch(&self.prefix, &self.params, &self.intermediates, byte);
                    self.clear_sequence();
                    self.state = State::Ground;
                }
                0x1b => {
                    self.clear_sequence();
                    self.state = State::Escape;
                }
                0x18 | 0x1a => {
                    self.clear_sequence();
                    self.state = State::Ground;
                }
                0x00..=0x1f => term.execute_byte(byte),
                _ => {
                    self.clear_sequence();
                    self.state = State::CsiIgnore;
                }
            },
            State::CsiIntermediate => match byte {
                0x20..=0x2f => {
                    if self.intermediates.len() < MAX_CSI_INTERMEDIATES {
                        self.intermediates.push(byte);
                    }
                }
                0x40..=0x7e => {
                    term.csi_dispatch(&self.prefix, &self.params, &self.intermediates, byte);
                    self.clear_sequence();
                    self.state = State::Ground;
                }
                0x1b => {
                    self.clear_sequence();
                    self.state = State::Escape;
                }
                0x18 | 0x1a => {
                    self.clear_sequence();
                    self.state = State::Ground;
                }
                0x00..=0x1f => term.execute_byte(byte),
                _ => {
                    self.clear_sequence();
                    self.state = State::CsiIgnore;
                }
            },
            State::CsiIgnore => match byte {
                0x40..=0x7e => {
                    self.clear_sequence();
                    self.state = State::Ground;
                }
                0x1b => {
                    self.clear_sequence();
                    self.state = State::Escape;
                }
                0x18 | 0x1a => {
                    self.clear_sequence();
                    self.state = State::Ground;
                }
                0x00..=0x1f => term.execute_byte(byte),
                _ => {}
            },
            State::Osc => match byte {
                0x07 => {
                    if !self.string_overflow {
                        term.osc_dispatch(&self.string);
                    }
                    self.clear_sequence();
                    self.state = State::Ground;
                }
                0x9c if self.string_utf8_need == 0 => {
                    if !self.string_overflow {
                        term.osc_dispatch(&self.string);
                    }
                    self.clear_sequence();
                    self.state = State::Ground;
                }
                0x1b => {
                    self.string_utf8_need = 0;
                    self.state = State::OscEsc;
                }
                0x18 | 0x1a => {
                    self.clear_sequence();
                    self.state = State::Ground;
                }
                _ => self.push_string_byte(byte, MAX_OSC),
            },
            State::OscEsc => match byte {
                b'\\' => {
                    if !self.string_overflow {
                        term.osc_dispatch(&self.string);
                    }
                    self.clear_sequence();
                    self.state = State::Ground;
                }
                _ => {
                    // A new escape sequence interrupted the unfinished OSC.
                    self.clear_sequence();
                    self.state = State::Escape;
                    self.escape(term, byte);
                }
            },
            State::Apc => match byte {
                0x9c if self.string_utf8_need == 0 => {
                    if !self.string_overflow {
                        term.apc_dispatch(&self.string);
                    }
                    self.clear_sequence();
                    self.state = State::Ground;
                }
                0x1b => {
                    self.string_utf8_need = 0;
                    self.state = State::ApcEsc;
                }
                0x18 | 0x1a => {
                    self.clear_sequence();
                    self.state = State::Ground;
                }
                _ => self.push_string_byte(byte, MAX_APC),
            },
            State::ApcEsc => match byte {
                b'\\' => {
                    if !self.string_overflow {
                        term.apc_dispatch(&self.string);
                    }
                    self.clear_sequence();
                    self.state = State::Ground;
                }
                _ => {
                    self.clear_sequence();
                    self.state = State::Escape;
                    self.escape(term, byte);
                }
            },
            State::Dcs => match byte {
                0x9c if self.string_utf8_need == 0 => {
                    if !self.string_overflow {
                        term.dcs_dispatch(&self.string);
                    }
                    self.clear_sequence();
                    self.state = State::Ground;
                }
                0x1b => {
                    self.string_utf8_need = 0;
                    self.state = State::DcsEsc;
                }
                0x18 | 0x1a => {
                    self.clear_sequence();
                    self.state = State::Ground;
                }
                _ => self.push_string_byte(byte, MAX_DCS),
            },
            State::DcsEsc => match byte {
                b'\\' => {
                    if !self.string_overflow {
                        term.dcs_dispatch(&self.string);
                    }
                    self.clear_sequence();
                    self.state = State::Ground;
                }
                _ => {
                    self.clear_sequence();
                    self.state = State::Escape;
                    self.escape(term, byte);
                }
            },
            State::IgnoreString => match byte {
                0x1b => {
                    self.string_utf8_need = 0;
                    self.state = State::IgnoreStringEsc;
                }
                0x9c if self.string_utf8_need == 0 => {
                    self.clear_sequence();
                    self.state = State::Ground;
                }
                0x18 | 0x1a => {
                    self.clear_sequence();
                    self.state = State::Ground;
                }
                _ => self.advance_string_utf8(byte),
            },
            State::IgnoreStringEsc => {
                if byte == b'\\' {
                    self.clear_sequence();
                    self.state = State::Ground;
                } else {
                    self.clear_sequence();
                    self.state = State::Escape;
                    self.escape(term, byte);
                }
            }
        }
    }

    fn ground(&mut self, term: &mut Terminal, byte: u8) {
        // 8-bit C1 controls can never begin a valid UTF-8 sequence, so
        // decoding them here keeps UTF-8 (including split sequences) intact.
        if self.utf8_need == 0 && (0x84..=0x9f).contains(&byte) {
            match byte {
                0x84 => term.execute_byte(0x0a),
                0x85 => {
                    term.execute_byte(0x0d);
                    term.execute_byte(0x0a);
                }
                0x88 => term.esc_dispatch(&[], b'H'),
                0x8d => term.esc_dispatch(&[], b'M'),
                0x90 => {
                    self.clear_sequence();
                    self.state = State::Dcs;
                }
                0x98 | 0x9e => {
                    self.clear_sequence();
                    self.state = State::IgnoreString;
                }
                0x9b => {
                    self.clear_sequence();
                    self.state = State::CsiEntry;
                }
                0x9c => {
                    self.clear_sequence();
                    self.state = State::Ground;
                }
                0x9d => {
                    self.clear_sequence();
                    self.state = State::Osc;
                }
                0x9f => {
                    self.clear_sequence();
                    self.state = State::Apc;
                }
                _ => term.print_char('\u{fffd}'),
            }
            return;
        }
        match byte {
            0x1b => {
                self.flush_utf8(term);
                self.clear_sequence();
                self.state = State::Escape;
            }
            0x00..=0x1f => {
                self.flush_utf8(term);
                term.execute_byte(byte);
            }
            0x7f => {
                self.flush_utf8(term);
            }
            0x20..=0x7e => {
                self.flush_utf8(term);
                term.print_char(byte as char);
            }
            _ => {
                // UTF-8 multibyte sequence.
                if self.utf8_need == 0 {
                    let (need, mask) = if (0xc2..=0xdf).contains(&byte) {
                        (1, 0x1f)
                    } else if (0xe0..=0xef).contains(&byte) {
                        (2, 0x0f)
                    } else if (0xf0..=0xf4).contains(&byte) {
                        (3, 0x07)
                    } else {
                        term.print_char('\u{fffd}');
                        return;
                    };
                    self.utf8_buf[0] = byte & mask;
                    self.utf8_len = 1;
                    self.utf8_need = need;
                } else if byte & 0xc0 == 0x80 {
                    self.utf8_buf[self.utf8_len] = byte & 0x3f;
                    self.utf8_len += 1;
                    self.utf8_need -= 1;
                    if self.utf8_need == 0 {
                        let seq_len = self.utf8_len;
                        let mut cp: u32 = 0;
                        for byte in &self.utf8_buf[..seq_len] {
                            cp = (cp << 6) | *byte as u32;
                        }
                        self.utf8_len = 0;
                        let min_cp = match seq_len {
                            2 => 0x80,
                            3 => 0x800,
                            4 => 0x10000,
                            _ => 0,
                        };
                        let ch = if cp < min_cp || cp > 0x10_FFFF {
                            '\u{fffd}'
                        } else {
                            char::from_u32(cp).unwrap_or('\u{fffd}')
                        };
                        term.print_char(ch);
                    }
                } else {
                    self.utf8_need = 0;
                    self.utf8_len = 0;
                    term.print_char('\u{fffd}');
                    // Reprocess this byte in Ground (it may be ESC/C0/ASCII).
                    self.ground(term, byte);
                }
            }
        }
    }

    fn flush_utf8(&mut self, term: &mut Terminal) {
        if self.utf8_need > 0 {
            self.utf8_need = 0;
            self.utf8_len = 0;
            term.print_char('\u{fffd}');
        }
    }

    fn escape(&mut self, term: &mut Terminal, byte: u8) {
        match byte {
            b'[' => {
                self.clear_sequence();
                self.state = State::CsiEntry;
            }
            b']' => {
                self.clear_sequence();
                self.state = State::Osc;
            }
            b'_' => {
                self.clear_sequence();
                self.state = State::Apc;
            }
            b'P' => {
                self.clear_sequence();
                self.state = State::Dcs;
            }
            b'^' | b'X' => {
                self.clear_sequence();
                self.state = State::IgnoreString;
            }
            b'\\' => {
                self.clear_sequence();
                self.state = State::Ground;
            }
            b' '..=b'/' => {
                if self.intermediates.len() < MAX_CSI_INTERMEDIATES {
                    self.intermediates.push(byte);
                }
                self.state = State::EscapeIntermediate;
            }
            b'0'..=b'~' => {
                term.esc_dispatch(&[], byte);
                self.clear_sequence();
                self.state = State::Ground;
            }
            0x1b => {
                self.clear_sequence();
                self.state = State::Escape;
            }
            0x18 | 0x1a => {
                self.clear_sequence();
                self.state = State::Ground;
            }
            0x00..=0x1f => term.execute_byte(byte),
            _ => {
                self.clear_sequence();
                self.state = State::Ground;
            }
        }
    }
}
