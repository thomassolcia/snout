//! Thumbnails are PNG files. libpng, which FreeType already brings into the program, opens the image, and here the chunks of the file and the size are taken care of.

use std::ffi::{c_char, c_int, c_void};
use std::ptr::{null, null_mut};

#[repr(C)]
struct Image {
    own: *mut c_void,
    version: u32,
    wide: u32,
    high: u32,
    format: u32,
    flags: u32,
    colors: u32,
    fault: u32,
    message: [c_char; 64],
}

#[link(name = "png16")]
unsafe extern "C" {
    fn png_image_begin_read_from_memory(image: *mut Image, raw: *const c_void, len: usize)
    -> c_int;
    fn png_image_finish_read(
        image: *mut Image,
        back: *const c_void,
        out: *mut c_void,
        stride: i32,
        colors: *mut c_void,
    ) -> c_int;
    fn png_image_free(image: *mut Image);
}

const VERSION: u32 = 1;
/// One byte for each color, blue, green, red and coverage, which is how the screen stores a pixel.
const DOTS: u32 = 0x13;
/// No thumbnail goes past this. A file that claims to be larger is not one, and opening it would use up the memory.
const MOST: u32 = 2048;

const START: &[u8] = b"\x89PNG\r\n\x1a\n";

/// An image ready for the screen, with each color already multiplied by how much the pixel covers.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub dots: Vec<u32>,
    pub wide: i32,
    pub high: i32,
}

/// The size that fits in `room` without changing the proportion. A smaller image stays as it is.
pub fn fit((wide, high): (i32, i32), room: (i32, i32)) -> (i32, i32) {
    let (w, h) = (i64::from(wide.max(1)), i64::from(high.max(1)));
    let (rw, rh) = (i64::from(room.0.max(1)), i64::from(room.1.max(1)));
    if w <= rw && h <= rh {
        return (w as i32, h as i32);
    }
    let part = |value: i64, up: i64, down: i64| ((value * up + down / 2) / down).max(1) as i32;
    if w * rh > h * rw {
        (rw as i32, part(h, rw, w))
    } else {
        (part(w, rh, h), rh as i32)
    }
}

impl Picture {
    /// Opens a PNG, already at the size that fits in `room`.
    pub fn read(raw: &[u8], room: (i32, i32)) -> Option<Self> {
        let mut image = Image {
            own: null_mut(),
            version: VERSION,
            wide: 0,
            high: 0,
            format: 0,
            flags: 0,
            colors: 0,
            fault: 0,
            message: [0; 64],
        };
        // SAFETY: the whole file is in `raw`, the buffer has the size the library said, and what it kept is freed at the end.
        let dots = unsafe {
            let is_open =
                png_image_begin_read_from_memory(&mut image, raw.as_ptr().cast(), raw.len()) != 0;
            let is_sane = (1..=MOST).contains(&image.wide) && (1..=MOST).contains(&image.high);
            let mut dots = Vec::new();
            let mut is_read = false;
            if is_open && is_sane {
                dots.resize((image.wide * image.high) as usize, 0u32);
                image.format = DOTS;
                let out = dots.as_mut_ptr().cast();
                is_read = png_image_finish_read(&mut image, null(), out, 0, null_mut()) != 0;
            }
            png_image_free(&mut image);
            is_read.then_some(dots)?
        };
        let whole = Self {
            dots: dots.into_iter().map(covered).collect(),
            wide: image.wide as i32,
            high: image.high as i32,
        };
        let size = fit((whole.wide, whole.high), room);
        Some(if size == (whole.wide, whole.high) {
            whole
        } else {
            whole.shrunk(size)
        })
    }

    /// Shrinks by averaging the pixels that become one, first in width and then in height.
    fn shrunk(&self, (wide, high): (i32, i32)) -> Self {
        let [w, h, to_w, to_h] = [self.wide, self.high, wide, high].map(|n| n as usize);
        let colors = |dot: u32| [24, 16, 8, 0].map(|shift| (dot >> shift & 0xFF) as f32);
        let mut lines = vec![[0f32; 4]; to_w * h];
        for (y, line) in lines.chunks_exact_mut(to_w).enumerate() {
            let own = &self.dots[y * w..][..w];
            for (x, out) in line.iter_mut().enumerate() {
                for (at, weight) in shares(x, w, to_w) {
                    let from = colors(own[at]);
                    (0..4).for_each(|c| out[c] += from[c] * weight);
                }
            }
        }
        let mut dots = Vec::with_capacity(to_w * to_h);
        let mut line = vec![[0f32; 4]; to_w];
        for y in 0..to_h {
            line.fill([0.0; 4]);
            for (at, weight) in shares(y, h, to_h) {
                for (out, from) in line.iter_mut().zip(&lines[at * to_w..]) {
                    (0..4).for_each(|c| out[c] += from[c] * weight);
                }
            }
            let whole = |dot: &[f32; 4]| dot.iter().fold(0, |out, c| out << 8 | (c + 0.5) as u32);
            dots.extend(line.iter().map(whole));
        }
        Self { dots, wide, high }
    }
}

/// The pixels that number `at` gathers when `many` become `few`, and the weight of each. The weights add up to 1.
fn shares(at: usize, many: usize, few: usize) -> impl Iterator<Item = (usize, f32)> {
    let step = many as f32 / few as f32;
    let (from, to) = (at as f32 * step, ((at + 1) as f32 * step).min(many as f32));
    let end = (to.ceil() as usize).min(many);
    (from as usize..end).map(move |one| {
        let part = to.min((one + 1) as f32) - from.max(one as f32);
        (one, part.max(0.0) / (to - from))
    })
}

/// The color already with the weight it has.
fn covered(dot: u32) -> u32 {
    let weight = dot >> 24;
    let part = |shift: u32| (((dot >> shift & 0xFF) * weight + 127) / 255) << shift;
    match weight {
        0xFF => dot,
        _ => weight << 24 | part(16) | part(8) | part(0),
    }
}

/// The chunks of the file: the four-letter name and what is inside. Stops at the first one that is cut short.
fn pieces(raw: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    let mut rest = raw.strip_prefix(START).unwrap_or_default();
    std::iter::from_fn(move || {
        let (len, after) = rest.split_first_chunk::<4>()?;
        let len = u32::from_be_bytes(*len) as usize;
        let (name, after) = after.split_first_chunk::<4>()?;
        let (body, after) = after.split_at_checked(len)?;
        rest = after.get(4..)?;
        Some((&name[..], body))
    })
}

/// The dimensions the file says it has.
pub fn size(raw: &[u8]) -> Option<(u32, u32)> {
    let (name, body) = pieces(raw).next()?;
    let (wide, rest) = body.split_first_chunk::<4>()?;
    let (high, _) = rest.split_first_chunk::<4>()?;
    (name == b"IHDR").then(|| (u32::from_be_bytes(*wide), u32::from_be_bytes(*high)))
}

/// What a thumbnail says about itself, such as the date of the file it was made from.
pub fn says<'a>(raw: &'a [u8], wanted: &str) -> Option<&'a [u8]> {
    let texts = pieces(raw).filter(|(name, _)| *name == b"tEXt");
    texts.map(|(_, body)| body).find_map(|body| {
        let end = body.iter().position(|b| *b == 0)?;
        (body[..end] == *wanted.as_bytes()).then(|| &body[end + 1..])
    })
}

/// The same drawing with these texts. The rest that is not image is left out.
pub fn tagged(raw: &[u8], texts: &[(&str, &str)]) -> Vec<u8> {
    let mut out = START.to_vec();
    let mut put = |name: &[u8], body: &[u8]| {
        out.extend((body.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend([name, body].concat());
        let sum = crc(&out[start..]);
        out.extend(sum.to_be_bytes());
    };
    for (name, body) in pieces(raw) {
        if ![&b"IHDR"[..], b"PLTE", b"tRNS", b"IDAT", b"IEND"].contains(&name) {
            continue;
        }
        put(name, body);
        if name == b"IHDR" {
            for (key, value) in texts {
                put(b"tEXt", format!("{key}\0{value}").as_bytes());
            }
        }
    }
    out
}

/// The checksum of each chunk.
fn crc(raw: &[u8]) -> u32 {
    !raw.iter().fold(!0, |sum, byte| {
        (0..8).fold(sum ^ u32::from(*byte), |sum, _| {
            sum >> 1 ^ if sum & 1 == 1 { 0xEDB8_8320 } else { 0 }
        })
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A PNG of a single color, with no compression at all, so as not to depend on whoever writes them.
    pub fn plain(wide: u32, high: u32, color: [u8; 4]) -> Vec<u8> {
        let mut rows = Vec::new();
        for _ in 0..high {
            rows.extend([0]);
            (0..wide).for_each(|_| rows.extend(color));
        }
        let mut body = vec![0x78, 0x01];
        let mut left = rows.chunks(0xFFFF).peekable();
        while let Some(part) = left.next() {
            body.push(u8::from(left.peek().is_none()));
            body.extend((part.len() as u16).to_le_bytes());
            body.extend((!(part.len() as u16)).to_le_bytes());
            body.extend(part);
        }
        let (a, b) = rows.iter().fold((1u32, 0u32), |(a, b), byte| {
            let a = (a + u32::from(*byte)) % 65521;
            (a, (b + a) % 65521)
        });
        body.extend((b << 16 | a).to_be_bytes());
        let mut head = [wide.to_be_bytes(), high.to_be_bytes()].concat();
        head.extend([8, 6, 0, 0, 0]);
        let mut raw = START.to_vec();
        for (name, body) in [(b"IHDR", &head), (b"IDAT", &body), (b"IEND", &Vec::new())] {
            raw.extend((body.len() as u32).to_be_bytes());
            let whole = [&name[..], body].concat();
            raw.extend(&whole);
            raw.extend(crc(&whole).to_be_bytes());
        }
        raw
    }

    #[test]
    fn image_opens_at_the_requested_size_with_the_right_color() {
        let raw = plain(400, 200, [0x20, 0x80, 0xF0, 0xFF]);
        let whole = Picture::read(&raw, (1000, 1000)).unwrap();
        assert_eq!((whole.wide, whole.high), (400, 200));
        assert!(whole.dots.iter().all(|dot| *dot == 0xFF20_80F0));
        let small = Picture::read(&raw, (96, 96)).unwrap();
        assert_eq!((small.wide, small.high), (96, 48));
        assert_eq!(small.dots.len(), 96 * 48);
        assert!(small.dots.iter().all(|dot| *dot == 0xFF20_80F0));
    }

    #[test]
    fn half_transparent_pixel_comes_with_its_weight() {
        let raw = plain(3, 2, [200, 100, 0, 128]);
        let picture = Picture::read(&raw, (96, 96)).unwrap();
        assert!(picture.dots.iter().all(|dot| *dot == 0x8064_3200));
    }

    #[test]
    fn shrinking_averages() {
        let picture = Picture {
            dots: vec![0xFF00_0000, 0xFFFF_FFFF, 0xFFFF_FFFF, 0xFF00_0000],
            wide: 2,
            high: 2,
        };
        assert_eq!(picture.shrunk((1, 1)).dots, [0xFF80_8080]);
        for (many, few) in [(256, 96), (171, 64), (7, 3), (5, 5), (3, 1)] {
            for at in 0..few {
                let sum: f32 = shares(at, many, few).map(|share| share.1).sum();
                assert!((sum - 1.0).abs() < 1e-3, "{many} in {few}: {sum}");
            }
        }
    }

    #[test]
    fn proportion_is_kept_and_nothing_grows() {
        assert_eq!(fit((400, 100), (120, 90)), (120, 30));
        assert_eq!(fit((100, 400), (120, 90)), (23, 90));
        assert_eq!(fit((40, 30), (120, 90)), (40, 30));
        assert_eq!(fit((4000, 1), (120, 90)), (120, 1));
        assert_eq!(fit((100, 100), (0, 0)), (1, 1));
    }

    #[test]
    fn texts_go_in_and_the_image_stays() {
        let raw = plain(4, 4, [1, 2, 3, 255]);
        assert_eq!(says(&raw, "Thumb::MTime"), None);
        let texts = [("Thumb::URI", "file:///a"), ("Thumb::MTime", "123")];
        let tagged = super::tagged(&raw, &texts);
        assert_eq!(says(&tagged, "Thumb::MTime"), Some(&b"123"[..]));
        assert_eq!(says(&tagged, "Thumb::URI"), Some(&b"file:///a"[..]));
        // libpng checks the checksums.
        assert_eq!(Picture::read(&tagged, (9, 9)), Picture::read(&raw, (9, 9)));
        // Tagging again replaces the texts instead of adding to them.
        let again = super::tagged(&tagged, &[("Thumb::MTime", "9")]);
        assert_eq!(says(&again, "Thumb::URI"), None);
        assert_eq!(says(&again, "Thumb::MTime"), Some(&b"9"[..]));
    }

    #[test]
    fn broken_file_does_not_become_an_image() {
        let raw = plain(8, 8, [1, 2, 3, 255]);
        for len in 0..raw.len() - 12 {
            assert_eq!(Picture::read(&raw[..len], (9, 9)), None, "{len}");
            _ = super::tagged(&raw[..len], &[]);
        }
        let mut huge = raw.clone();
        huge[16..20].copy_from_slice(&60_000u32.to_be_bytes());
        assert_eq!(Picture::read(&huge, (9, 9)), None);
        assert_eq!(Picture::read(b"GIF89a", (9, 9)), None);
    }

    #[test]
    fn checksum_is_the_standard_one() {
        assert_eq!(crc(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc(b"IEND"), 0xAE42_6082);
    }
}
