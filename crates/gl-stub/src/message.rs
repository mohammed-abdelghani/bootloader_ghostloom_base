//! Boot-key window message asset builder (docs/02-components.md, docs/03-building.md) — HOST
//! side only (the firmware never parses fonts or shapes text: the message
//! reaches the stub as a pre-rendered 1bpp bitmap baked into the image).
//!
//! Pipeline: `assets/fonts/msg-glyphs.txt` (hand-drawn glyphs, CC0) +
//! `assets/strings/window-message.txt` (texts) → contextual shaping
//! (Arabic iso/init/med/fin by neighbour join classes, runs laid RTL) →
//! packed 1bpp bitmap (rows MSB-first, byte-aligned) → `msg-<lang>.bin`,
//! plus a PNG preview for human review. Deterministic: same inputs produce
//! byte-identical output (docs/03-building.md rule 2).
//!
//! This is NOT the UI font engine ( stays open for GLB main): the stub
//! carries no shaper — see [`crate::draw`] for the runtime blit.

use std::{
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};

/// Canvas line height: Arabic baseline row 10 of 13 → offset 3 in a 16-row
/// canvas (baseline canvas row 13); the 2x Latin grid lands at rows 0..13.
const CANVAS_BASE: u32 = 13;
const CANVAS_HEIGHT: u32 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MsgError {
    /// Structural problem in the glyph table (header, counts, charset).
    BadGlyphTable(&'static str),
    /// A language line missing from the strings file.
    MissingLanguage,
    /// The shaper produced a form that the table does not carry.
    MissingGlyph(&'static str),
    /// The rendered bitmap exceeds its size budget.
    BudgetExceeded(usize, usize),
}

/// One glyph: art rows plus its join metadata.
#[derive(Debug, Clone)]
pub struct Glyph {
    pub name: String,
    pub join_r: bool,
    pub join_l: bool,
    pub scale: u32,
    pub base: u32,
    pub rows: Vec<String>,
}

impl Glyph {
    fn width(&self) -> u32 {
        self.rows[0].chars().count() as u32
    }
}

/// Parsed glyph table.
#[derive(Debug, Clone, Default)]
pub struct GlyphTable {
    pub font: String,
    pub glyphs: Vec<Glyph>,
}

impl GlyphTable {
    /// Parse the table (strict: exact row counts, widths, charset).
    pub fn parse(src: &str) -> Result<GlyphTable, MsgError> {
        let mut t = GlyphTable::default();
        let mut lines = src
            .lines()
            .filter(|l| !l.trim_start().starts_with("//") && !l.trim().is_empty());
        while let Some(line) = lines.next() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let mut tok = line.split_whitespace();
            match tok.next() {
                Some("font") => {
                    t.font = tok
                        .next()
                        .ok_or(MsgError::BadGlyphTable("font name missing"))?
                        .to_string();
                }
                Some("height") => {
                    // canvas hint; the rasterizer uses CANVAS_HEIGHT/CHAIN
                    let _ = tok
                        .next()
                        .and_then(|v| v.parse::<u32>().ok())
                        .ok_or(MsgError::BadGlyphTable("height malformed"))?;
                }
                Some("glyph") => {
                    let name = tok
                        .next()
                        .ok_or(MsgError::BadGlyphTable("glyph name missing"))?
                        .to_string();
                    let jr =
                        parse_flag(tok.next().ok_or(MsgError::BadGlyphTable("joinR missing"))?)?;
                    let jl =
                        parse_flag(tok.next().ok_or(MsgError::BadGlyphTable("joinL missing"))?)?;
                    let scale =
                        parse_num(tok.next().ok_or(MsgError::BadGlyphTable("scale missing"))?)?;
                    let width =
                        parse_num(tok.next().ok_or(MsgError::BadGlyphTable("width missing"))?)?
                            as usize;
                    let nrows =
                        parse_num(tok.next().ok_or(MsgError::BadGlyphTable("rows missing"))?)?
                            as usize;
                    let base =
                        parse_num(tok.next().ok_or(MsgError::BadGlyphTable("base missing"))?)?;
                    let mut rows = Vec::new();
                    for _ in 0..nrows {
                        let row = lines.next().ok_or(MsgError::BadGlyphTable(
                            "unexpected end of table inside glyph",
                        ))?;
                        let row = row.trim_end();
                        if row.chars().count() != width
                            || !row.chars().all(|c| c == '.' || c == '#')
                        {
                            return Err(MsgError::BadGlyphTable("bad glyph row"));
                        }
                        rows.push(row.to_string());
                    }
                    let _ = base; // validated implicitly by shape/raster tests
                    t.glyphs.push(Glyph {
                        name,
                        join_r: jr,
                        join_l: jl,
                        scale,
                        base,
                        rows,
                    });
                }
                _ => return Err(MsgError::BadGlyphTable("unknown directive")),
            }
        }
        if t.glyphs.is_empty() {
            return Err(MsgError::BadGlyphTable("no glyphs"));
        }
        Ok(t)
    }
}

fn parse_flag(s: &str) -> Result<bool, MsgError> {
    match s {
        "0" => Ok(false),
        "1" => Ok(true),
        _ => Err(MsgError::BadGlyphTable("join flag not 0/1")),
    }
}

fn parse_num(s: &str) -> Result<u32, MsgError> {
    s.parse::<u32>()
        .map_err(|_| MsgError::BadGlyphTable("number malformed"))
}

/// Arabic letter → (table base name, joins_next). Every letter in the
/// message joins the previous one (right side), so only the forward class
/// distinguishes init/med from iso/fin.
fn arabic_class(c: char) -> Option<(&'static str, bool)> {
    let (n, jn) = match c {
        'ا' => ("alef", false),
        'إ' => ("alefh", false),
        'ض' => ("dad", true),
        'غ' => ("ghain", true),
        'ط' => ("tah", true),
        'ع' => ("ain", true),
        'ل' => ("lam", true),
        'ى' => ("maqsura", false),
        'ز' => ("zay", false),
        'ر' => ("ra", false),
        'ف' => ("fa", true),
        'ص' => ("sad", true),
        'و' => ("waw", false),
        'ت' => ("ta", true),
        _ => return None,
    };
    Some((n, jn))
}

fn latin_name(c: char) -> Option<&'static str> {
    let n = match c {
        'P' => "l_P",
        'U' => "l_U",
        'V' => "l_V",
        'G' => "l_G",
        'L' => "l_L",
        'B' => "l_B",
        '(' => "l_lp",
        ')' => "l_rp",
        ' ' => "l_space",
        c if c.is_ascii_lowercase() => match c {
            'r' => "l_r",
            'e' => "l_e",
            's' => "l_s",
            'o' => "l_o",
            'l' => "l_l",
            'u' => "l_u",
            'm' => "l_m",
            'p' => "l_p",
            't' => "l_t",
            'n' => "l_n",
            'd' => "l_d",
            'h' => "l_h",
            'b' => "l_b",
            'a' => "l_a",
            _ => return None,
        },
        _ => return None,
    };
    Some(n)
}

/// One item of the visual layout: a glyph reference.
#[derive(Debug, Clone, Copy)]
struct Item<'t> {
    glyph: &'t Glyph,
}

/// Segment by script; returns (segment, is_arabic) pairs in logical order.
/// Arabic forms use a lookahead: the medial/initial choice depends on the
/// NEXT glyph actually being an Arabic letter (spaces and Latin runs break
/// the join), not merely on the letter's join class.
fn segments<'t>(text: &str, table: &'t GlyphTable) -> Result<Vec<(Vec<Item<'t>>, bool)>, MsgError> {
    // pass 1: classify into (arabic-letter runs | latin runs | gaps)
    let mut out: Vec<(Vec<Item<'t>>, bool)> = Vec::new();
    // pre-scan the text to know, for each char, whether an Arabic letter
    // follows it within the same Arabic run
    let chars: Vec<char> = text.chars().collect();
    // arabic_next[i] = "the IMMEDIATE next char is an Arabic letter" (a
    // space or a Latin run breaks the join)
    let arabic_next: Vec<bool> = chars
        .iter()
        .skip(1)
        .map(|n| arabic_class(*n).is_some())
        .chain(std::iter::once(false))
        .collect();

    let mut prev_joins_next = false;
    for (i, &c) in chars.iter().enumerate() {
        if let Some((base, joins_next)) = arabic_class(c) {
            let seg = ensure(&mut out, true);
            // the current letter must itself join forward (ا/و/ر/ز never do)
            let next_joins = arabic_next[i] && joins_next;
            let form = if prev_joins_next && next_joins {
                "med"
            } else if prev_joins_next {
                "fin"
            } else if next_joins {
                "init"
            } else {
                "iso"
            };
            let name: String = format!("a_{base}_{form}");
            let g = table
                .glyphs
                .iter()
                .find(|g| g.name == name)
                .ok_or(MsgError::MissingGlyph("arabic form"))?;
            seg.push(Item { glyph: g });
            prev_joins_next = joins_next;
        } else if c == ' ' {
            if let Some((items, _)) = out.last_mut() {
                let g = table
                    .glyphs
                    .iter()
                    .find(|g| g.name == "l_space")
                    .ok_or(MsgError::MissingGlyph("space"))?;
                items.push(Item { glyph: g });
            }
            prev_joins_next = false;
        } else if let Some(name) = latin_name(c) {
            let seg = ensure(&mut out, false);
            let g = table
                .glyphs
                .iter()
                .find(|g| g.name == name)
                .ok_or(MsgError::MissingGlyph("latin char"))?;
            seg.push(Item { glyph: g });
            prev_joins_next = false;
        } else {
            return Err(MsgError::MissingGlyph("unsupported char"));
        }
    }
    Ok(out)
}

fn ensure<'a, 't>(out: &'a mut Vec<(Vec<Item<'t>>, bool)>, arabic: bool) -> &'a mut Vec<Item<'t>> {
    if let Some((_, is_ar)) = out.last() {
        if *is_ar == arabic {
            // continue the open segment
        } else {
            out.push((Vec::new(), arabic));
        }
    } else {
        out.push((Vec::new(), arabic));
    }
    let last = out.last_mut();
    match last {
        Some((items, _)) => items,
        None => std::unreachable!("segment list empty after push"),
    }
}

/// Shape + rasterize `text` into the packed 1bpp bitmap (rows MSB-first,
/// byte-aligned stride). Visual order: Arabic runs are laid right-to-left —
/// the run sequence is reversed and each Arabic run's glyphs are reversed;
/// Latin runs stay left-to-right inside their span.
pub fn render(text: &str, table: &GlyphTable) -> Result<MessageBitmap, MsgError> {
    let segs = segments(text, table)?;
    // visual order: reverse the run sequence; reverse glyphs inside Arabic runs
    let mut visual: Vec<Item> = Vec::new();
    for (items, is_ar) in segs.iter().rev() {
        if *is_ar {
            for item in items.iter().rev() {
                visual.push(*item);
            }
        } else {
            for item in items.iter() {
                visual.push(*item);
            }
        }
    }

    // layout: 1px gap between glyphs
    let mut width: u32 = 0;
    for (i, item) in visual.iter().enumerate() {
        width += item.glyph.width() * item.glyph.scale;
        if i + 1 < visual.len() {
            width += 1;
        }
    }
    let stride = width.div_ceil(8) as usize;
    let mut data = vec![0u8; stride * CANVAS_HEIGHT as usize];

    let mut pen = 0u32;
    for item in &visual {
        let g = item.glyph;
        let y_top: i32 = CANVAS_BASE as i32 - (g.base * g.scale + g.scale - 1) as i32;
        for (ry, row) in g.rows.iter().enumerate() {
            for (rx, ch) in row.chars().enumerate() {
                if ch != '#' {
                    continue;
                }
                for sy in 0..g.scale {
                    for sx in 0..g.scale {
                        let x = (pen + rx as u32 * g.scale + sx) as usize;
                        let y = (y_top + (ry as u32 * g.scale + sy) as i32) as usize;
                        if y < CANVAS_HEIGHT as usize && x < width as usize {
                            data[y * stride + x / 8] |= 0x80 >> (x % 8);
                        }
                    }
                }
            }
        }
        pen += g.width() * g.scale + 1;
    }
    Ok(MessageBitmap {
        width,
        height: CANVAS_HEIGHT,
        stride,
        data,
    })
}

/// The packed 1bpp bitmap consumed by `draw` (firmware) and the PNG writer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageBitmap {
    pub width: u32,
    pub height: u32,
    pub stride: usize,
    pub data: Vec<u8>,
}

/// Size budget per message bitmap (docs/03-building.md rule 5).
pub const MSG_BUDGET: usize = 2048;

impl MessageBitmap {
    pub fn check_budget(&self) -> Result<(), MsgError> {
        if self.data.len() > MSG_BUDGET {
            return Err(MsgError::BudgetExceeded(self.data.len(), MSG_BUDGET));
        }
        Ok(())
    }

    /// 8-bit grayscale preview (ink = black on white) for human review.
    pub fn preview(&self) -> Vec<u8> {
        let mut out = vec![255u8; (self.width * self.height) as usize];
        for y in 0..self.height as usize {
            for x in 0..self.width as usize {
                let bit = (self.data[y * self.stride + x / 8] >> (7 - (x % 8))) & 1;
                if bit == 1 {
                    out[y * self.width as usize + x] = 0;
                }
            }
        }
        out
    }

    /// Minimal grayscale PNG (8-bit, color type 0, zlib stored blocks) so the
    /// rendered message can be reviewed without any external dependency.
    pub fn png(&self) -> Vec<u8> {
        let gray = self.preview();
        let mut raw = Vec::with_capacity((self.width as usize + 1) * self.height as usize);
        for y in 0..self.height as usize {
            raw.push(0); // filter: none
            raw.extend_from_slice(&gray[y * self.width as usize..(y + 1) * self.width as usize]);
        }
        let mut out = Vec::new();
        out.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&self.width.to_be_bytes());
        ihdr.extend_from_slice(&self.height.to_be_bytes());
        ihdr.extend_from_slice(&[8, 0, 0, 0, 0]); // depth 8, grayscale, deflate, adaptive, none
        chunk(&mut out, b"IHDR", &ihdr);
        let z = zlib_store(&raw);
        chunk(&mut out, b"IDAT", &z);
        chunk(&mut out, b"IEND", &[]);
        out
    }
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], body: &[u8]) {
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    let mut c = Vec::with_capacity(4 + body.len());
    c.extend_from_slice(kind);
    c.extend_from_slice(body);
    out.extend_from_slice(&crc32(&c).to_be_bytes());
}

fn crc32(data: &[u8]) -> u32 {
    // standard CRC-32 (IEEE), table-free
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let lsb = crc & 1;
            crc >>= 1;
            if lsb == 1 {
                crc ^= 0xEDB8_8320;
            }
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn zlib_store(data: &[u8]) -> Vec<u8> {
    let mut z = vec![0x78, 0x01];
    let mut i = 0;
    while i < data.len() {
        let n = (data.len() - i).min(65535);
        let last = i + n >= data.len();
        z.push(if last { 1 } else { 0 });
        z.extend_from_slice(&(n as u16).to_le_bytes());
        z.extend_from_slice(&(!(n as u16)).to_le_bytes());
        z.extend_from_slice(&data[i..i + n]);
        i += n;
    }
    z.extend_from_slice(&adler32(data).to_be_bytes());
    z
}

#[cfg(test)]
mod tests {
    use super::{GlyphTable, MSG_BUDGET, render};
    use std::{format, string::String, string::ToString};

    const GLYPHS: &str = include_str!("../../../assets/fonts/msg-glyphs.txt");
    const STRINGS: &str = include_str!("../../../assets/strings/window-message.txt");

    fn table() -> GlyphTable {
        match GlyphTable::parse(GLYPHS) {
            Ok(t) => t,
            Err(e) => panic!("glyph table broken: {e:?}"),
        }
    }

    fn text(lang: &str) -> String {
        for line in STRINGS.lines() {
            let line = line.trim_start();
            if line.starts_with(&format!("{lang}:")) {
                return line[lang.len() + 1..].trim().to_string();
            }
        }
        String::new()
    }

    #[test]
    fn glyph_table_parses() {
        // spec: docs/03-building.md (msg-<lang>.bin built from source)
        let t = table();
        assert_eq!(t.font, "msg13");
        assert!(t.glyphs.len() >= 40, "expected the full message glyph set");
    }

    #[test]
    fn arabic_message_renders_within_budget() {
        // spec: docs/02-components.md (baked message bitmap per language)
        let t = table();
        let bm = render(&text("ar"), &t);
        let bm = match bm {
            Ok(b) => b,
            Err(e) => panic!("ar render failed: {e:?}"),
        };
        assert!(bm.width > 100, "arabic line too short: {}", bm.width);
        assert_eq!(bm.height, 16);
        bm.check_budget().map_err(|e| panic!("budget: {e:?}")).ok();
    }

    #[test]
    fn english_message_renders_within_budget() {
        let t = table();
        let bm = render(&text("en"), &t)
            .map_err(|e| panic!("en render: {e:?}"))
            .ok()
            .unwrap();
        assert!(bm.width > bm.height * 10, "english line proportions off");
        bm.check_budget().map_err(|e| panic!("budget: {e:?}")).ok();
        assert!(bm.data.len() <= MSG_BUDGET);
    }

    #[test]
    fn rendering_is_deterministic() {
        // spec: docs/03-building.md rule 2 (same inputs → same hash)
        let t = table();
        let a = render(&text("ar"), &t)
            .map_err(|e| panic!("{e:?}"))
            .ok()
            .unwrap();
        let b = render(&text("ar"), &t)
            .map_err(|e| panic!("{e:?}"))
            .ok()
            .unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn shaper_fails_loudly_on_unknown_glyphs() {
        // build-time failure, never a silently-garbled bitmap
        let t = table();
        assert!(render("Splüh", &t).is_err());
    }

    #[test]
    fn ink_exists_in_both_lines() {
        let t = table();
        for lang in ["ar", "en"] {
            let bm = render(&text(lang), &t)
                .map_err(|e| panic!("{e:?}"))
                .ok()
                .unwrap();
            assert!(bm.data.iter().any(|&b| b != 0), "{lang} bitmap empty");
        }
    }
}
