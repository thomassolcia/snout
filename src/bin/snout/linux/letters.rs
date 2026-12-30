//! The letters: fontconfig says which file the font is in, HarfBuzz picks and positions the glyphs, and FreeType paints them. They are the same three libraries GTK uses, called with nothing in between.

use super::canvas::{Area, Canvas};
use super::popup::px;
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_long, c_uint, c_void};
use std::io;
use std::ops::Range;
use std::ptr::{null, null_mut};
use std::sync::Mutex;

#[repr(C)]
#[derive(Clone, Copy)]
struct Vector {
    x: c_long,
    y: c_long,
}

#[repr(C)]
struct Bitmap {
    rows: c_uint,
    width: c_uint,
    pitch: c_int,
    buffer: *const u8,
    num_grays: u16,
    pixel_mode: u8,
    palette_mode: u8,
    palette: *const c_void,
}

#[repr(C)]
struct Slot {
    links: [*const c_void; 3],
    glyph_index: c_uint,
    generic: [*const c_void; 2],
    metrics: [c_long; 8],
    linear: [c_long; 2],
    advance: Vector,
    format: c_uint,
    bitmap: Bitmap,
    left: c_int,
    top: c_int,
}

#[repr(C)]
struct Sizes {
    face: *const c_void,
    generic: [*const c_void; 2],
    ppem: [u16; 2],
    scale: [c_long; 2],
    ascender: c_long,
    descender: c_long,
}

/// Only the start of the FreeType structure, as far as it matters.
#[repr(C)]
struct Face {
    counts: [c_long; 5],
    names: [*const c_char; 2],
    num_fixed_sizes: c_int,
    available_sizes: *const c_void,
    num_charmaps: c_int,
    charmaps: *const c_void,
    generic: [*const c_void; 2],
    bbox: [c_long; 4],
    units: [u16; 8],
    glyph: *const Slot,
    size: *const Sizes,
}

#[repr(C)]
struct Info {
    codepoint: u32,
    mask: u32,
    cluster: u32,
    vars: [u32; 2],
}

#[repr(C)]
struct Place {
    x_advance: i32,
    y_advance: i32,
    x_offset: i32,
    y_offset: i32,
    var: u32,
}

#[link(name = "freetype")]
unsafe extern "C" {
    fn FT_Init_FreeType(library: *mut *mut c_void) -> c_int;
    fn FT_New_Face(
        library: *mut c_void,
        path: *const c_char,
        index: c_long,
        face: *mut *mut Face,
    ) -> c_int;
    fn FT_Set_Pixel_Sizes(face: *mut Face, wide: c_uint, high: c_uint) -> c_int;
    fn FT_Get_Char_Index(face: *mut Face, letter: std::ffi::c_ulong) -> c_uint;
    fn FT_Set_Transform(face: *mut Face, matrix: *const c_void, delta: *const Vector);
    fn FT_Load_Glyph(face: *mut Face, glyph: c_uint, flags: i32) -> c_int;
}

#[link(name = "harfbuzz")]
unsafe extern "C" {
    fn hb_ft_font_create_referenced(face: *mut Face) -> *mut c_void;
    fn hb_ft_font_changed(font: *mut c_void);
    fn hb_ft_font_set_load_flags(font: *mut c_void, flags: c_int);
    fn hb_buffer_create() -> *mut c_void;
    fn hb_buffer_clear_contents(buffer: *mut c_void);
    fn hb_buffer_add_utf8(
        buffer: *mut c_void,
        text: *const u8,
        len: c_int,
        start: c_uint,
        count: c_int,
    );
    fn hb_buffer_guess_segment_properties(buffer: *mut c_void);
    fn hb_shape(font: *mut c_void, buffer: *mut c_void, features: *const c_void, count: c_uint);
    fn hb_buffer_get_glyph_infos(buffer: *mut c_void, len: *mut c_uint) -> *const Info;
    fn hb_buffer_get_glyph_positions(buffer: *mut c_void, len: *mut c_uint) -> *const Place;
}

#[link(name = "fontconfig")]
unsafe extern "C" {
    fn FcNameParse(name: *const c_char) -> *mut c_void;
    fn FcCharSetCreate() -> *mut c_void;
    fn FcCharSetAddChar(set: *mut c_void, letter: u32) -> c_int;
    fn FcCharSetDestroy(set: *mut c_void);
    fn FcPatternAddCharSet(
        pattern: *mut c_void,
        object: *const c_char,
        set: *const c_void,
    ) -> c_int;
    fn FcConfigSubstitute(config: *mut c_void, pattern: *mut c_void, kind: c_uint) -> c_int;
    fn FcDefaultSubstitute(pattern: *mut c_void);
    fn FcFontMatch(config: *mut c_void, pattern: *mut c_void, result: *mut c_uint) -> *mut c_void;
    fn FcPatternGetString(
        pattern: *const c_void,
        object: *const c_char,
        at: c_int,
        out: *mut *const c_char,
    ) -> c_uint;
    fn FcPatternGetInteger(
        pattern: *const c_void,
        object: *const c_char,
        at: c_int,
        out: *mut c_int,
    ) -> c_uint;
    fn FcPatternDestroy(pattern: *mut c_void);
    fn FcFini();
}

/// The outline is only hinted vertically, which is how GTK draws: the letters are sharp without changing width.
const LIGHT: i32 = 1 << 16;
const RENDER: i32 = 1 << 2;
const GRAY: u8 = 2;

/// Releasing the font list while another thread is searching it crashes the program. The window has a single thread for this, but the tests have several.
static LIST: Mutex<()> = Mutex::new(());

/// The file of the `family` font that has `letter`, and which of those inside it.
fn find(family: &str, letter: Option<char>) -> Option<(CString, c_long)> {
    let family = CString::new(family).ok()?;
    let _list = LIST.lock();
    // SAFETY: the objects are created and released here, and the path is copied before releasing what holds it.
    unsafe {
        let pattern = FcNameParse(family.as_ptr());
        if let Some(letter) = letter {
            let set = FcCharSetCreate();
            FcCharSetAddChar(set, letter as u32);
            FcPatternAddCharSet(pattern, c"charset".as_ptr(), set);
            FcCharSetDestroy(set);
        }
        FcConfigSubstitute(null_mut(), pattern, 0);
        FcDefaultSubstitute(pattern);
        let mut result = 0;
        let found = FcFontMatch(null_mut(), pattern, &mut result);
        FcPatternDestroy(pattern);
        if found.is_null() {
            return None;
        }
        let (mut path, mut index) = (null(), 0);
        let status = FcPatternGetString(found, c"file".as_ptr(), 0, &mut path);
        FcPatternGetInteger(found, c"index".as_ptr(), 0, &mut index);
        let path = (status == 0).then(|| CStr::from_ptr(path).to_owned());
        FcPatternDestroy(found);
        Some((path?, c_long::from(index)))
    }
}

struct Font {
    face: *mut Face,
    shaper: *mut c_void,
    path: (CString, c_long),
    size: i32,
}

/// A ready glyph, with its corner relative to the tip of the pen.
struct Glyph {
    left: i32,
    top: i32,
    wide: i32,
    start: usize,
    end: usize,
}

struct Piece {
    font: usize,
    glyph: u32,
    /// In 64ths of a pixel, from the start of the text.
    x: i32,
    y: i32,
    cluster: usize,
}

/// An already measured text, to draw and to know where each letter is.
#[derive(Default)]
pub struct Run {
    pieces: Vec<Piece>,
    wide: i32,
}

impl Run {
    pub fn wide(&self) -> f32 {
        self.wide as f32 / 64.0
    }

    /// Where the letter at position `at` of the text starts.
    pub fn at(&self, at: usize) -> f32 {
        let found = self.pieces.iter().find(|p| p.cluster >= at);
        found.map_or(self.wide(), |p| p.x as f32 / 64.0)
    }

    /// The position in the text closest to `x`, for clicks.
    pub fn near(&self, x: f32, len: usize) -> usize {
        let ends = self.pieces.iter().map(|p| p.cluster).chain([len]);
        let far = |at: &usize| (self.at(*at) - x).abs();
        ends.min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or(len)
    }
}

/// The font weight.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Style {
    #[default]
    Plain,
    Strong,
}

/// The regular font size on a screen at 100%, in pixels. The others are a fraction of it, in `design`.
const LETTER: i32 = 13;
/// The ready glyphs take at most this much. A list with many alphabets, seen at several sizes, would go past what the whole rest of the program uses.
const MOST_INK: usize = 512 << 10;

pub fn letter(zoom: u32, (up, down): (i32, i32)) -> i32 {
    px(zoom, LETTER * up) / down
}

pub struct Letters {
    library: *mut c_void,
    buffer: *mut c_void,
    family: String,
    fonts: Vec<Font>,
    /// The bold one, which is only opened when someone uses it.
    strong: Option<usize>,
    /// The font that has each letter missing from the main one. Looking for it is expensive and the result does not change.
    others: HashMap<char, usize>,
    glyphs: HashMap<(usize, i32, u32, u8), Glyph>,
    ink: Vec<u8>,
}

impl Letters {
    pub fn open(family: &str) -> io::Result<Self> {
        let mut library = null_mut();
        // SAFETY: the address receives the library, which lasts until the end of the program.
        if unsafe { FT_Init_FreeType(&mut library) } != 0 {
            return Err(io::Error::other("FreeType"));
        }
        let mut letters = Self {
            library,
            // SAFETY: the call takes nothing.
            buffer: unsafe { hb_buffer_create() },
            family: family.to_owned(),
            fonts: Vec::new(),
            strong: None,
            others: HashMap::new(),
            glyphs: HashMap::new(),
            ink: Vec::new(),
        };
        let first = find(family, None).and_then(|path| letters.load(path));
        // The list of all the computer's fonts only comes back to memory if a letter is missing.
        let list = LIST.lock();
        // SAFETY: nothing from fontconfig was kept, and nobody else is using it.
        unsafe { FcFini() };
        drop(list);
        first.map(|_| letters).ok_or(io::ErrorKind::NotFound.into())
    }

    fn load(&mut self, path: (CString, c_long)) -> Option<usize> {
        if let Some(at) = self.fonts.iter().position(|f| f.path == path) {
            return Some(at);
        }
        let mut face = null_mut();
        // SAFETY: the path is zero-terminated, and the font is only used if it opened.
        unsafe {
            if FT_New_Face(self.library, path.0.as_ptr(), path.1, &mut face) != 0 {
                return None;
            }
            FT_Set_Pixel_Sizes(face, 0, 13);
            let shaper = hb_ft_font_create_referenced(face);
            hb_ft_font_set_load_flags(shaper, LIGHT);
            self.fonts.push(Font {
                face,
                shaper,
                path,
                size: 13,
            });
        }
        Some(self.fonts.len() - 1)
    }

    fn resize(&mut self, font: usize, size: i32) {
        let font = &mut self.fonts[font];
        if font.size != size {
            font.size = size;
            // SAFETY: the font is open.
            unsafe {
                FT_Set_Pixel_Sizes(font.face, 0, size as c_uint);
                hb_ft_font_changed(font.shaper);
            }
        }
    }

    fn font_of(&mut self, letter: char, main: usize) -> usize {
        // SAFETY: the font is open.
        let has = unsafe { FT_Get_Char_Index(self.fonts[main].face, letter as _) } != 0;
        if has || letter.is_control() {
            return main;
        }
        if let Some(font) = self.others.get(&letter) {
            return *font;
        }
        let found = find(&self.family.clone(), Some(letter));
        let font = found.and_then(|path| self.load(path)).unwrap_or(0);
        self.others.insert(letter, font);
        font
    }

    /// How far the letter goes up and down from the baseline.
    pub fn heights(&mut self, size: i32) -> (i32, i32) {
        self.resize(0, size);
        // SAFETY: the open font has the metrics of the chosen size.
        let sizes = unsafe { &*(*self.fonts[0].face).size };
        let whole = |v: c_long| (v as f32 / 64.0).round() as i32;
        (whole(sizes.ascender), whole(-sizes.descender))
    }

    /// The baseline of a text at mid-height of `area`.
    pub fn base(&mut self, area: Area, size: i32) -> i32 {
        let (up, down) = self.heights(size);
        area.y + (area.h - up - down) / 2 + up
    }

    fn strong(&mut self) -> usize {
        if let Some(font) = self.strong {
            return font;
        }
        let found = find(&format!("{}:semibold", self.family), None);
        let font = found.and_then(|path| self.load(path)).unwrap_or(0);
        *self.strong.insert(font)
    }

    pub fn measure(&mut self, text: &str, size: i32) -> Run {
        self.measure_as(text, size, Style::Plain)
    }

    pub fn measure_as(&mut self, text: &str, size: i32, style: Style) -> Run {
        let main = match style {
            Style::Plain => 0,
            Style::Strong => self.strong(),
        };
        let mut run = Run::default();
        let mut start = 0;
        while start < text.len() {
            let mut letters = text[start..].char_indices();
            let font = self.font_of(letters.next().unwrap().1, main);
            // A space or a combining accent does not switch fonts in the middle of a word.
            let end = letters.find(|(_, c)| !c.is_whitespace() && self.font_of(*c, main) != font);
            let end = end.map_or(text.len(), |(at, _)| start + at);
            self.shape(text, start..end, font, size, &mut run);
            start = end;
        }
        run
    }

    fn shape(&mut self, text: &str, part: Range<usize>, font: usize, size: i32, run: &mut Run) {
        self.resize(font, size);
        // SAFETY: the piece is inside the text, and both lists have the size the library reports.
        unsafe {
            hb_buffer_clear_contents(self.buffer);
            let (len, count) = (text.len() as c_int, part.len() as c_int);
            hb_buffer_add_utf8(self.buffer, text.as_ptr(), len, part.start as c_uint, count);
            hb_buffer_guess_segment_properties(self.buffer);
            hb_shape(self.fonts[font].shaper, self.buffer, null(), 0);
            let mut len = 0;
            let infos = hb_buffer_get_glyph_infos(self.buffer, &mut len);
            let places = hb_buffer_get_glyph_positions(self.buffer, &mut len);
            for at in 0..len as usize {
                let (info, place) = (&*infos.add(at), &*places.add(at));
                // The fonts have no glyph for it, and each editor picks the width.
                if text.as_bytes()[info.cluster as usize] == b'\t' {
                    run.pieces.push(Piece {
                        font,
                        glyph: FT_Get_Char_Index(self.fonts[font].face, ' ' as _),
                        x: run.wide,
                        y: 0,
                        cluster: info.cluster as usize,
                    });
                    run.wide += size * 64 * 5 / 4;
                    continue;
                }
                run.pieces.push(Piece {
                    font,
                    glyph: info.codepoint,
                    x: run.wide + place.x_offset,
                    y: place.y_offset,
                    cluster: info.cluster as usize,
                });
                run.wide += place.x_advance;
            }
        }
    }

    /// Draws with the baseline at `y`. `color` gets the position in the text, so the highlighted stretch can have another color.
    pub fn draw(
        &mut self,
        canvas: &mut Canvas,
        run: &Run,
        size: i32,
        (x, y): (f32, i32),
        color: impl Fn(usize) -> u32,
    ) {
        if self.ink.len() > MOST_INK {
            self.ink.clear();
            self.glyphs.clear();
        }
        for piece in &run.pieces {
            let pen = (x * 64.0) as i32 + piece.x;
            // Four positions inside the pixel are enough for the spacing between letters to look even.
            let (whole, quarter) = (pen >> 6, (pen & 63) >> 4);
            let key = (piece.font, size, piece.glyph, quarter as u8);
            if !self.glyphs.contains_key(&key) {
                self.paint(key);
            }
            let glyph = &self.glyphs[&key];
            let (left, top) = (whole + glyph.left, y - glyph.top - (piece.y >> 6));
            let ink = &self.ink[glyph.start..glyph.end];
            let color = color(piece.cluster);
            for (row, line) in ink.chunks_exact(glyph.wide.max(1) as usize).enumerate() {
                for (column, weight) in line.iter().enumerate() {
                    let (x, y) = (left + column as i32, top + row as i32);
                    canvas.dot(x, y, color, u32::from(*weight));
                }
            }
        }
    }

    fn paint(&mut self, key: (usize, i32, u32, u8)) {
        let (font, size, glyph, quarter) = key;
        self.resize(font, size);
        let face = self.fonts[font].face;
        let start = self.ink.len();
        let delta = Vector {
            x: c_long::from(quarter) * 16,
            y: 0,
        };
        let mut made = Glyph {
            left: 0,
            top: 0,
            wide: 0,
            start,
            end: start,
        };
        // SAFETY: the font is open, and the glyph is copied before it paints another.
        unsafe {
            FT_Set_Transform(face, null(), &delta);
            let status = FT_Load_Glyph(face, glyph, LIGHT | RENDER);
            FT_Set_Transform(face, null(), null());
            let slot = &*(*face).glyph;
            let map = &slot.bitmap;
            if status == 0 && map.pixel_mode == GRAY && !map.buffer.is_null() {
                (made.left, made.top) = (slot.left, slot.top);
                made.wide = map.width as i32;
                for row in 0..map.rows as isize {
                    let line = map.buffer.offset(row * map.pitch as isize);
                    let line = std::slice::from_raw_parts(line, map.width as usize);
                    self.ink.extend_from_slice(line);
                }
                made.end = self.ink.len();
            }
        }
        self.glyphs.insert(key, made);
    }

    /// The longest start of `text` that fits in `wide`, with the ellipsis, and how much of it was left.
    pub fn fit(&mut self, text: &str, size: i32, wide: f32) -> (Run, usize) {
        self.fit_as(text, size, wide, Style::Plain)
    }

    pub fn fit_as(&mut self, text: &str, size: i32, wide: f32, style: Style) -> (Run, usize) {
        let run = self.measure_as(text, size, style);
        if run.wide() <= wide {
            return (run, text.len());
        }
        let room = wide - self.measure_as("…", size, style).wide();
        let ends = text.char_indices().map(|(at, _)| at);
        let end = ends
            .take_while(|at| run.at(*at) <= room)
            .last()
            .unwrap_or(0);
        let shown = format!("{}…", &text[..end]);
        (self.measure_as(&shown, size, style), end)
    }

    /// Where each line of a long text starts and ends so it fits in `wide`. It breaks between words and, in one that does not fit by itself, in the middle of it.
    pub fn lines(&mut self, text: &str, size: i32, wide: f32) -> Vec<Range<usize>> {
        let mut out = Vec::new();
        let mut start = 0;
        for whole in text.split('\n') {
            let run = self.measure(whole, size);
            // From back to front, the letters come in screen order and not in text order.
            let mut steps: Vec<(usize, f32)> = Vec::with_capacity(run.pieces.len());
            let ends = run.pieces.iter().skip(1).map(|piece| piece.x);
            for (piece, end) in run.pieces.iter().zip(ends.chain([run.wide])) {
                steps.push((piece.cluster, (end - piece.x) as f32 / 64.0));
            }
            steps.sort_by_key(|step| step.0);
            let (mut from, mut x) = (0, 0.0);
            // The end of the last word, and how much the line had up to there.
            let mut word = None;
            for (at, step) in steps {
                let is_gap = whole[at..].starts_with([' ', '\t']);
                if x + step > wide && at > from && !is_gap {
                    let (end, taken) = word.take().unwrap_or((at, x));
                    out.push(start + from..start + end);
                    (from, x) = (end, x - taken);
                }
                x += step;
                if is_gap {
                    word = Some((at + 1, x));
                }
            }
            out.push(start + from..start + whole.len());
            start += whole.len() + 1;
        }
        out
    }

    /// A name in up to two lines, with the stretch of it that is on each one. What does not fit on the second becomes an ellipsis.
    pub fn two_lines(&mut self, text: &str, size: i32, wide: f32) -> Vec<(Run, Range<usize>)> {
        let lines = self.lines(text, size, wide);
        let mut out = Vec::new();
        for part in lines.iter().take(2) {
            let is_last = out.len() == 1 && lines.len() > 2;
            let end = if is_last { text.len() } else { part.end };
            let words = text[part.start..end].trim_end();
            let (run, kept) = self.fit(words, size, wide);
            out.push((run, part.start..part.start + kept));
        }
        out
    }

    /// The text in lines that fit in `wide`, broken between words. The breaks it already has stay.
    pub fn wrap(&mut self, text: &str, size: i32, wide: f32) -> Vec<String> {
        let mut out = Vec::new();
        for whole in text.lines() {
            let mut line = String::new();
            for word in whole.split_inclusive(' ') {
                let longer = format!("{line}{word}");
                if !line.is_empty() && self.measure(longer.trim_end(), size).wide() > wide {
                    out.push(line.trim_end().to_owned());
                    line = word.to_owned();
                } else {
                    line = longer;
                }
            }
            out.push(line.trim_end().to_owned());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_text_fits_with_an_ellipsis() {
        let mut letters = Letters::open("sans").unwrap();
        let text = "um nome de arquivo bem comprido, com violão no meio.mkv";
        let whole = letters.measure(text, 13).wide();
        for wide in [20.0, 60.0, 140.0, whole - 1.0] {
            let (run, end) = letters.fit(text, 13, wide);
            assert!(run.wide() <= wide, "{wide}");
            assert!(end < text.len() && text.is_char_boundary(end));
        }
        assert_eq!(letters.fit(text, 13, whole).1, text.len());
    }

    #[test]
    fn long_text_becomes_lines_without_losing_anything() {
        let mut letters = Letters::open("sans").unwrap();
        let long = "x".repeat(300);
        let text = format!("um texto com várias palavras, que não cabe\n\n\tfim {long} e mais");
        for wide in [40.0, 90.0, 200.0, 5000.0] {
            let lines = letters.lines(&text, 13, wide);
            // Together they are the text, without the breaks it already had.
            let whole: String = lines.iter().map(|line| &text[line.clone()]).collect();
            assert_eq!(whole, text.replace('\n', ""), "{wide}");
            for line in &lines {
                let shown = text[line.clone()].trim_end();
                let is_letter = shown.trim_start().chars().count() <= 1;
                assert!(
                    is_letter || letters.measure(shown, 13).wide() <= wide,
                    "{wide}: {shown}"
                );
            }
        }
        let lines = letters.lines(&text, 13, 5000.0);
        assert_eq!((lines.len(), lines[1].len()), (3, 0));
        let only = |lines: Vec<Range<usize>>, one| assert_eq!(lines, std::slice::from_ref(&one));
        only(letters.lines("", 13, 50.0), 0..0);
        // A word only moves to the next line if it does not fit on this one.
        let whole = letters.measure("uma duas", 13).wide();
        only(letters.lines("uma duas", 13, whole), 0..8);
        assert_eq!(letters.lines("uma duas", 13, whole - 1.0), [0..4, 4..8]);
    }

    #[test]
    fn name_takes_at_most_two_lines() {
        let mut letters = Letters::open("sans").unwrap();
        let mut parts = |name: &str| -> Vec<Range<usize>> {
            let lines = letters.two_lines(name, 13, 100.0);
            assert!(lines.iter().all(|(run, _)| run.wide() <= 100.0), "{name}");
            lines.into_iter().map(|(_, part)| part).collect()
        };
        assert_eq!(parts("praia.jpg"), std::slice::from_ref(&(0..9)));
        let name = "férias na praia de Itamambuca, primeiro dia.jpg";
        let two = parts(name);
        assert_eq!((two.len(), two[0].start), (2, 0));
        assert!(two[1].end < name.len());
        assert_eq!(parts(&"x".repeat(200)).len(), 2);
    }

    #[test]
    fn click_lands_on_the_closest_letter() {
        let mut letters = Letters::open("sans").unwrap();
        let text = "violão";
        let run = letters.measure(text, 16);
        for (at, _) in text.char_indices() {
            assert_eq!(run.near(run.at(at) + 0.5, text.len()), at);
        }
        assert_eq!(run.near(9999.0, text.len()), text.len());
    }
}
