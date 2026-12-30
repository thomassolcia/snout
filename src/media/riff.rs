//! WAV, AVI, WebP and AIFF, which are a list of parts with a name and a size.

use super::*;

/// The texts of an information list.
fn info(raw: &[u8], tags: &mut Tags) {
    let mut at = 0;
    while let (Some(name), Some(len)) = (raw.get(at..at + 4), le32(raw, at + 4)) {
        let len = len as usize;
        let end = (at + 8).saturating_add(len).min(raw.len());
        let text = loose(&raw[at + 8..end]);
        match name {
            b"INAM" => tags.text(names::TITLE, &text),
            b"IART" => tags.text(names::ARTIST, &text),
            b"IPRD" => tags.text(names::ALBUM, &text),
            b"IGNR" => tags.text(names::GENRE, &text),
            b"ICMT" => tags.text(names::COMMENT, &text),
            b"ICOP" => tags.text(names::COPYRIGHT, &text),
            b"ICRD" => tags.year(&text),
            b"ITRK" | b"IPRT" => tags.track(&text),
            _ => {}
        }
        at = end + (len & 1);
    }
}

/// What is in a piece that says what the sound is like.
fn sound(raw: &[u8], tags: &mut Tags) -> Option<u32> {
    tags.number(names::CHANNELS, le16(raw, 2)?);
    tags.number(names::SAMPLES, le32(raw, 4)?);
    let rate = le32(raw, 8)?;
    tags.number(names::AUDIO_BITRATE, f64::from(rate) * 8.0);
    Some(rate)
}

pub fn read<F: Read + Seek>(from: &mut Source<F>, head: &[u8], tags: &mut Tags) -> Option<()> {
    let kind: [u8; 4] = head.get(8..12)?.try_into().ok()?;
    if ![b"WAVE", b"AVI ", b"WEBP"].contains(&&kind) {
        return None;
    }
    let (mut at, mut rate) = (12, 0);
    for _ in 0..PARTS {
        let Some(part) = from.all(at, 12).or_else(|| from.all(at, 8)) else {
            break;
        };
        let len = u64::from(le32(&part, 4)?);
        let mut body = || from.some(at + 8, len as usize);
        match (&kind, &part[..4]) {
            (b"WEBP", name) => _ = image::webp(name, &body(), tags),
            (b"WAVE", b"fmt ") => rate = sound(&body(), tags)?,
            (b"WAVE", b"data") if rate > 0 => {
                let len = len.min(from.len - at - 8);
                tags.seconds(len as f64 / f64::from(rate));
            }
            (_, b"LIST") => match part.get(8..12)? {
                b"INFO" => info(body().get(4..)?, tags),
                b"hdrl" => movie(&body(), tags)?,
                _ => {}
            },
            _ => {}
        }
        at += 8 + len + (len & 1);
    }
    if &kind == b"AVI " {
        tags.rate_from(names::VIDEO_BITRATE, from.len);
    }
    let field = match &kind {
        b"WEBP" => names::IMAGE_WIDTH,
        b"AVI " => names::VIDEO_WIDTH,
        _ => names::SAMPLES,
    };
    tags.get(field).map(drop)
}

/// The header of an AVI.
fn movie(raw: &[u8], tags: &mut Tags) -> Option<()> {
    let mut at = 4;
    let mut is_sound = false;
    while let (Some(name), Some(len)) = (raw.get(at..at + 4), le32(raw, at + 4)) {
        let body = raw.get(at + 8..)?;
        match name {
            b"avih" => {
                let (step, count) = (le32(body, 0)?, le32(body, 16)?);
                tags.number(names::VIDEO_WIDTH, le32(body, 32)?);
                tags.number(names::VIDEO_HEIGHT, le32(body, 36)?);
                if step > 0 {
                    tags.number(names::VIDEO_RATE, (1e9 / f64::from(step)).round());
                    tags.seconds(f64::from(step) * f64::from(count) / 1e6);
                }
            }
            // A track has its header and its format in there.
            b"LIST" => {
                at += 12;
                continue;
            }
            b"strh" => is_sound = body.starts_with(b"auds"),
            b"strf" if is_sound => _ = sound(body, tags),
            _ => {}
        }
        at = at.checked_add(8 + len as usize + (len as usize & 1))?;
    }
    Some(())
}

pub fn aiff<F: Read + Seek>(from: &mut Source<F>, tags: &mut Tags) -> Option<()> {
    if ![b"AIFF", b"AIFC"].contains(&from.all(8, 4)?.first_chunk()?) {
        return None;
    }
    let mut at = 12;
    for _ in 0..PARTS {
        let Some(part) = from.all(at, 8) else {
            break;
        };
        let len = u64::from(be32(&part, 4)?);
        let body = |from: &mut Source<F>| from.some(at + 8, len as usize);
        match &part[..4] {
            b"COMM" => {
                let raw = body(from);
                let (channels, frames, bits) = (be16(&raw, 0)?, be32(&raw, 2)?, be16(&raw, 6)?);
                // The sample rate comes in an 80-bit number, and here it is always a whole number.
                let power = i32::from(be16(&raw, 8)?) - 16383 - 63;
                let rate = be64(&raw, 10)? as f64 * f64::from(power).exp2();
                tags.number(names::CHANNELS, channels);
                tags.number(names::SAMPLES, rate);
                tags.seconds(f64::from(frames) / rate);
                let bits = f64::from(channels) * f64::from(bits);
                tags.number(names::AUDIO_BITRATE, rate * bits);
            }
            b"NAME" => tags.text(names::TITLE, &loose(&body(from))),
            b"AUTH" => tags.text(names::ARTIST, &loose(&body(from))),
            b"(c) " => tags.text(names::COPYRIGHT, &loose(&body(from))),
            b"ID3 " => _ = id3::tag(&body(from), tags),
            _ => {}
        }
        at += 8 + len + (len & 1);
    }
    tags.get(names::SAMPLES).map(drop)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{number, read_all, text};
    use super::*;

    #[test]
    fn wav_says_how_long_it_lasts() {
        let tags = read_all(include_bytes!("../../tests/sound.wav").to_vec(), "wav");
        assert_eq!(number(&tags, names::DURATION), 5_000_000.0);
        assert_eq!(number(&tags, names::AUDIO_BITRATE), 64_000.0);
        assert_eq!(number(&tags, names::SAMPLES), 8_000.0);
    }

    #[test]
    fn avi_and_aiff() {
        let long = |n: u32| n.to_le_bytes();
        let mut avih = [long(40_000), long(0), long(0), long(0), long(250)].concat();
        avih.extend([long(0), long(1), long(0), long(1280), long(720)].concat());
        let mut raw = b"RIFF\0\0\0\0AVI LIST".to_vec();
        raw.extend(long(4 + 8 + avih.len() as u32));
        raw.extend(b"hdrlavih");
        raw.extend(long(avih.len() as u32));
        raw.extend(avih);
        raw.extend(b"LIST\x12\0\0\0INFOINAM\x05\0\0\0Festa\0");
        let tags = read_all(raw, "avi");
        assert_eq!(number(&tags, names::VIDEO_WIDTH), 1280.0);
        assert_eq!(number(&tags, names::VIDEO_RATE), 25_000.0);
        assert_eq!(number(&tags, names::DURATION), 10.0 * SECOND);
        assert_eq!(text(&tags, names::TITLE), "Festa");

        let mut raw = b"FORM\0\0\0\0AIFFCOMM\0\0\0\x12\0\x02\0\0\xAC\x44\0\x10".to_vec();
        raw.extend(b"\x40\x0E\xAC\x44\0\0\0\0\0\0");
        let tags = read_all(raw, "aiff");
        assert_eq!(number(&tags, names::SAMPLES), 44_100.0);
        assert_eq!(number(&tags, names::DURATION), SECOND);
    }
}
