//! The image formats: how many pixels it has and, for camera ones, how it was taken.

use super::exif::{self, Tiff};
use super::*;

fn size(tags: &mut Tags, wide: impl Into<f64>, tall: impl Into<f64>, bits: impl Into<f64>) {
    tags.number(names::IMAGE_WIDTH, wide);
    tags.number(names::IMAGE_HEIGHT, tall);
    tags.number(names::IMAGE_BITS, bits);
}

pub fn jpeg<F: Read + Seek>(from: &mut Source<F>, tags: &mut Tags) -> Option<()> {
    let mut at = 2;
    for _ in 0..PARTS {
        let head = from.all(at, 4)?;
        if head[0] != 0xFF {
            return None;
        }
        match head[1] {
            // A marker may come with padding in front.
            0xFF => {
                at += 1;
                continue;
            }
            // From here on it is the image.
            0xDA | 0xD9 => break,
            _ => {}
        }
        let len = u64::from(be16(&head, 2)?).max(2);
        match head[1] {
            0xC0..=0xCF if ![0xC4, 0xC8, 0xCC].contains(&head[1]) => {
                let frame = from.all(at + 4, 6)?;
                let bits = u16::from(frame[0]) * u16::from(frame[5]);
                size(tags, be16(&frame, 3)?, be16(&frame, 1)?, bits);
            }
            0xE1 => {
                let raw = from.some(at + 4, len as usize - 2);
                if let Some(raw) = raw.strip_prefix(b"Exif\0\0") {
                    exif::read(raw, tags);
                } else if let Some(raw) = raw.strip_prefix(b"http://ns.adobe.com/xap/1.0/\0") {
                    exif::xmp(raw, tags);
                }
            }
            _ => {}
        }
        at += 2 + len;
    }
    tags.get(names::IMAGE_WIDTH).map(drop)
}

pub fn png<F: Read + Seek>(from: &mut Source<F>, tags: &mut Tags) -> Option<()> {
    let mut at = 8;
    for _ in 0..PARTS {
        let Some(head) = from.all(at, 8) else {
            break;
        };
        let len = be32(&head, 0)?;
        let mut body = || from.some(at + 8, len as usize);
        match &head[4..] {
            b"IHDR" => {
                let raw = body();
                let parts = match raw.get(9)? {
                    2 => 3,
                    4 => 2,
                    6 => 4,
                    _ => 1,
                };
                let bits = u16::from(*raw.get(8)?) * parts;
                size(tags, be32(&raw, 0)?, be32(&raw, 4)?, bits);
            }
            b"eXIf" => _ = exif::read(&body(), tags),
            b"tEXt" => {
                let raw = body();
                let (name, text) = raw.split_at(raw.iter().position(|b| *b == 0).unwrap_or(0));
                let field = match name {
                    b"Title" => names::TITLE,
                    b"Author" => names::AUTHOR,
                    b"Description" => names::SUBJECT,
                    b"Copyright" => names::COPYRIGHT,
                    b"Comment" => names::COMMENT,
                    _ => "",
                };
                if !field.is_empty() {
                    tags.text(field, &loose(text));
                }
            }
            b"iTXt" => {
                let raw = body();
                if raw.starts_with(b"XML:com.adobe.xmp\0") {
                    exif::xmp(&raw, tags);
                }
            }
            b"IDAT" | b"IEND" => break,
            _ => {}
        }
        at += 12 + u64::from(len);
    }
    tags.get(names::IMAGE_WIDTH).map(drop)
}

pub fn gif(head: &[u8], tags: &mut Tags) -> Option<()> {
    let bits = (head.get(10)? & 7) + 1;
    size(tags, le16(head, 6)?, le16(head, 8)?, bits);
    Some(())
}

pub fn bmp(head: &[u8], tags: &mut Tags) -> Option<()> {
    if le32(head, 14)? == 12 {
        size(tags, le16(head, 18)?, le16(head, 20)?, le16(head, 24)?);
        return Some(());
    }
    // With a negative height, the rows run from top to bottom.
    let tall = (le32(head, 22)? as i32).unsigned_abs();
    size(tags, le32(head, 18)?, tall, le16(head, 28)?);
    Some(())
}

pub fn psd(head: &[u8], tags: &mut Tags) -> Option<()> {
    let bits = u32::from(be16(head, 12)?) * u32::from(be16(head, 22)?);
    size(tags, be32(head, 18)?, be32(head, 14)?, bits);
    Some(())
}

/// GIMP's.
pub fn xcf(head: &[u8], tags: &mut Tags) -> Option<()> {
    size(tags, be32(head, 14)?, be32(head, 18)?, 0u8);
    Some(())
}

/// An icon is the same picture in several sizes, and the largest counts.
pub fn icon<F: Read + Seek>(from: &mut Source<F>, tags: &mut Tags) -> Option<()> {
    let head = from.all(0, 6)?;
    let raw = from.some(6, usize::from(le16(&head, 4)?) * 16);
    let side = |byte: u8| if byte == 0 { 256 } else { u16::from(byte) };
    let all = raw.as_chunks::<16>().0.iter();
    let best = all.max_by_key(|one| u32::from(side(one[0])) * u32::from(side(one[1])))?;
    size(tags, side(best[0]), side(best[1]), le16(best, 6)?);
    Some(())
}

/// TIFF and the raw files of almost every camera, which are TIFFs with a thumbnail and the real photo in different tables. The largest counts.
pub fn tiff<F: Read + Seek>(from: &mut Source<F>, tags: &mut Tags) -> Option<()> {
    let mut get = |at: usize, count: usize| from.all(at as u64, count);
    let (mut tiff, first) = Tiff::new(&mut get)?;
    let (mut todo, mut seen) = (vec![first], Vec::new());
    let mut best = (0.0, 0.0, 0.0);
    while let Some(at) = todo.pop() {
        if at == 0 || seen.contains(&at) || seen.len() > 20 {
            continue;
        }
        seen.push(at);
        let Some((entries, next)) = tiff.table(at) else {
            continue;
        };
        let (mut wide, mut tall, mut bits, mut parts) = (0.0, 0.0, 1.0, 1.0);
        for entry in &entries {
            match entry.tag {
                0x0100 => wide = tiff.number(entry),
                0x0101 => tall = tiff.number(entry),
                0x0102 => bits = tiff.number(entry),
                0x0115 => parts = tiff.number(entry),
                0x014A => todo.extend(tiff.numbers(entry).iter().map(|at| *at as usize)),
                // Panasonic's keeps the size somewhere else.
                0x0002 => wide = tiff.number(entry),
                0x0003 => tall = tiff.number(entry),
                _ => {}
            }
        }
        if wide * tall > best.0 * best.1 {
            best = (wide, tall, bits * parts);
        }
        exif::table(&mut tiff, &entries, tags);
        todo.push(next);
    }
    size(tags, best.0, best.1, best.2);
    tags.get(names::IMAGE_WIDTH).map(drop)
}

/// The parts of a WebP, which come in a RIFF box.
pub fn webp(name: &[u8], raw: &[u8], tags: &mut Tags) -> Option<()> {
    let three = |at| Some(le32(&[raw.get(at..at + 3)?, &[0]].concat(), 0)? + 1);
    match name {
        b"VP8X" => {
            let bits = if raw.first()? & 0x10 != 0 { 32u8 } else { 24 };
            size(tags, three(4)?, three(7)?, bits);
        }
        b"VP8 " => size(tags, le16(raw, 6)? & 0x3FFF, le16(raw, 8)? & 0x3FFF, 24u8),
        b"VP8L" => {
            let sides = le32(raw, 1)?;
            let bits = if sides & 1 << 28 != 0 { 32u8 } else { 24 };
            size(tags, (sides & 0x3FFF) + 1, (sides >> 14 & 0x3FFF) + 1, bits);
        }
        b"EXIF" => exif::read(raw.strip_prefix(b"Exif\0\0").unwrap_or(raw), tags)?,
        b"XMP " => exif::xmp(raw, tags),
        _ => {}
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::super::tests::{number, read_all, text};
    use super::exif::tests::exif;
    use super::*;

    fn sides(tags: &Tags) -> (f64, f64, f64) {
        (
            number(tags, names::IMAGE_WIDTH),
            number(tags, names::IMAGE_HEIGHT),
            number(tags, names::IMAGE_BITS),
        )
    }

    #[test]
    fn jpeg_says_size_and_camera() {
        let tags = read_all(include_bytes!("../../tests/photo.jpg").to_vec(), "jpg");
        assert_eq!(sides(&tags), (48.0, 32.0, 24.0));
        assert_eq!(text(&tags, names::MODEL), "Focinho 3000");
        assert!(matches!(tags.get(names::TAKEN), Some(Value::Date(_))));
    }

    #[test]
    fn png_and_webp_say_the_size() {
        let chunk = |name: &[u8], body: &[u8]| {
            [&(body.len() as u32).to_be_bytes(), name, body, &[0; 4]].concat()
        };
        let mut raw = b"\x89PNG\r\n\x1a\n".to_vec();
        raw.extend(chunk(b"IHDR", b"\0\0\x02\x80\0\0\x01\xE0\x08\x06\0\0\0"));
        raw.extend(chunk(b"tEXt", b"Title\0Mapa da casa"));
        raw.extend(chunk(b"IDAT", b"x"));
        let tags = read_all(raw, "png");
        assert_eq!(sides(&tags), (640.0, 480.0, 32.0));
        assert_eq!(text(&tags, names::TITLE), "Mapa da casa");

        let mut raw = b"RIFF\x40\0\0\0WEBPVP8X\x0A\0\0\0".to_vec();
        raw.extend(b"\0\0\0\0\x7F\x02\0\xDF\x01\0");
        assert_eq!(sides(&read_all(raw, "webp")), (640.0, 480.0, 24.0));
    }

    #[test]
    fn camera_raw_counts_the_photo_not_the_thumbnail() {
        // The first table is the thumbnail's, and points to the photo's.
        let long = |n: u32| n.to_le_bytes().to_vec();
        let mut raw = exif(
            false,
            &[
                (0x0100, 4, 1, long(160)),
                (0x0101, 4, 1, long(120)),
                (0x0110, 2, 4, b"D90\0".to_vec()),
                (0x014A, 4, 1, long(200)),
            ],
        );
        raw.resize(200, 0);
        let photo = [
            (0x0100, 4, 1, long(4288)),
            (0x0101, 4, 1, long(2848)),
            (0x0102, 3, 1, vec![12, 0]),
        ];
        raw.extend(&exif(false, &photo)[8..]);
        let tags = read_all(raw, "nef");
        assert_eq!(sides(&tags), (4288.0, 2848.0, 12.0));
        assert_eq!(text(&tags, names::MODEL), "D90");
    }

    #[test]
    fn the_ones_with_a_simple_header() {
        let mut bmp = b"BM\0\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x20\x03\0\0".to_vec();
        bmp.extend((-600i32).to_le_bytes());
        bmp.extend([1, 0, 24, 0]);
        assert_eq!(sides(&read_all(bmp, "bmp")), (800.0, 600.0, 24.0));
        let gif = b"GIF89a\x40\x01\xF0\0\xF7\0\0".to_vec();
        assert_eq!(sides(&read_all(gif, "gif")), (320.0, 240.0, 8.0));
        let mut icon = b"\0\0\x01\0\x02\0".to_vec();
        icon.extend(b"\x10\x10\0\0\x01\0\x20\0\0\0\0\0\0\0\0\0");
        icon.extend(b"\0\0\0\0\x01\0\x20\0\0\0\0\0\0\0\0\0");
        assert_eq!(sides(&read_all(icon, "ico")), (256.0, 256.0, 32.0));
    }
}
